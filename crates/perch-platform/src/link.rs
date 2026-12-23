//! 接続元ごとに `perch bridge` を起動し、切れたらつなぎ直す。
//! WSL を必要以上に動かし続けないよう、セッションがない間は何も起動しない。

use std::{
    collections::{BTreeSet, HashMap},
    fs,
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    process::{ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

use perch_proto::{AgentMessage, UiMessage};

use crate::hub::{Hub, ToUi};

const WAKE_EVERY: Duration = Duration::from_millis(500);
const LIST_EVERY: Duration = Duration::from_secs(10);
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_LAST: Duration = Duration::from_secs(30);
/// 待ち時間がここまで延びたら、3回続けて失敗しているので画面に出す。
const TROUBLED_AT: Duration = Duration::from_secs(4);

/// `bridge` を起動するシェルが返す、つながらない理由。
pub const NOT_INSTALLED: i32 = 101;
pub const OUTDATED: i32 = 102;

/// 接続元の一覧と、つなぎ方。
pub trait Sources: Send + 'static {
    /// いま動いているもの。止まっているものを起こしてはいけない。
    fn running(&self) -> io::Result<BTreeSet<String>>;
    fn bridge(&self, name: &str) -> Command;
    /// 古い `perch` を入れ替える。
    fn update(&self, name: &str) -> io::Result<()>;
}

enum Event {
    Said(String, AgentMessage),
    Closed(String, Option<i32>),
    Ui(UiMessage),
    ShowEverything,
    Connect(String),
}

#[derive(Clone)]
pub struct Link(Sender<Event>);

impl Link {
    pub fn send(&self, message: UiMessage) {
        let _ = self.0.send(Event::Ui(message));
    }

    /// 画面が開いた、または読み込み直した。
    pub fn show_everything(&self) {
        let _ = self.0.send(Event::ShowEverything);
    }

    pub fn connect(&self, name: &str) {
        let _ = self.0.send(Event::Connect(name.to_owned()));
    }
}

enum Peer {
    Connected {
        input: ChildStdin,
        /// 接続している間に新しい合図があったか。終わる間際に始まったセッションを拾う。
        woken: bool,
    },
    Retrying(Instant),
}

type Show = Box<dyn FnMut(&Hub, ToUi) + Send>;

struct Manager<S> {
    sources: S,
    wake_dir: PathBuf,
    hub: Hub,
    peers: HashMap<String, Peer>,
    /// 続けて失敗している相手の、前回の待ち時間。
    waits: HashMap<String, Duration>,
    running: BTreeSet<String>,
    sender: Sender<Event>,
    events: Receiver<Event>,
    show: Show,
}

/// `wake_dir` には、`perch wrap` が起動した時に接続元の名前のファイルが置かれる。
pub fn start(
    sources: impl Sources,
    wake_dir: PathBuf,
    show: impl FnMut(&Hub, ToUi) + Send + 'static,
) -> io::Result<Link> {
    fs::create_dir_all(&wake_dir)?;
    // 動いていない間に残った合図では、もう止まっている WSL を起こしてしまう。
    // 動いているものには、合図がなくても最初につなぐ。
    for entry in fs::read_dir(&wake_dir)?.flatten() {
        let _ = fs::remove_file(entry.path());
    }
    let (sender, events) = mpsc::channel();
    let link = Link(sender.clone());
    let manager = Manager {
        sources,
        wake_dir,
        hub: Hub::default(),
        peers: HashMap::new(),
        waits: HashMap::new(),
        running: BTreeSet::new(),
        sender,
        events,
        show: Box::new(show),
    };
    thread::Builder::new()
        .name("link".into())
        .spawn(move || manager.run())?;
    Ok(link)
}

impl<S: Sources> Manager<S> {
    fn run(mut self) {
        let mut wake_at = Instant::now();
        let mut list_at = wake_at;
        loop {
            let now = Instant::now();
            if now >= wake_at {
                wake_at = now + WAKE_EVERY;
                self.read_wakes();
                self.retry(now);
            }
            if now >= list_at {
                list_at = now + LIST_EVERY;
                self.list();
            }
            let wait = wake_at
                .min(list_at)
                .saturating_duration_since(Instant::now());
            match self.events.recv_timeout(wait) {
                Ok(event) => self.handle(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn handle(&mut self, event: Event) {
        let messages = match event {
            Event::Said(name, message) => {
                self.waits.remove(&name);
                let mut messages = self.hub.reached(&name);
                messages.extend(self.hub.receive(&name, message));
                messages
            }
            Event::Closed(name, code) => return self.closed(&name, code),
            Event::ShowEverything => self.hub.everything(),
            Event::Connect(name) => return self.connect(&name),
            Event::Ui(message) => return self.pass_on(&message),
        };
        self.tell(messages);
    }

    fn tell(&mut self, messages: Vec<ToUi>) {
        for message in messages {
            (self.show)(&self.hub, message);
        }
    }

    fn read_wakes(&mut self) {
        let Ok(entries) = fs::read_dir(&self.wake_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let _ = fs::remove_file(entry.path());
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            match self.peers.get_mut(&name) {
                Some(Peer::Connected { woken, .. }) => *woken = true,
                _ => self.connect(&name),
            }
        }
    }

    /// 前に見た時から新しく動き始めたものにだけ、1回つないでみる。
    fn list(&mut self) {
        let Ok(running) = self.sources.running() else {
            return;
        };
        let started: Vec<_> = running.difference(&self.running).cloned().collect();
        self.running = running;
        for name in started {
            if !self.peers.contains_key(&name) {
                self.connect(&name);
            }
        }
    }

    fn retry(&mut self, now: Instant) {
        let due: Vec<_> = self
            .peers
            .iter()
            .filter(|(_, peer)| matches!(peer, Peer::Retrying(at) if *at <= now))
            .map(|(name, _)| name.clone())
            .collect();
        for name in due {
            // 止められた WSL を、つなぎ直しのために起こさない。
            match self.sources.running() {
                Ok(running) if !running.contains(&name) => self.forget(&name),
                _ => self.connect(&name),
            }
        }
    }

    fn connect(&mut self, name: &str) {
        if matches!(self.peers.get(name), Some(Peer::Connected { .. })) {
            return;
        }
        match self.open(name) {
            Ok(input) => {
                let peer = Peer::Connected {
                    input,
                    woken: false,
                };
                self.peers.insert(name.to_owned(), peer);
            }
            Err(error) => self.retry_later(name, &error.to_string()),
        }
    }

    fn open(&self, name: &str) -> io::Result<ChildStdin> {
        let mut child = self
            .sources
            .bridge(name)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let pipe = || io::Error::other("標準入出力がない");
        let input = child.stdin.take().ok_or_else(pipe)?;
        let output = child.stdout.take().ok_or_else(pipe)?;
        let (sender, name) = (self.sender.clone(), name.to_owned());
        thread::Builder::new().spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if let Ok(message) = serde_json::from_str(&line) {
                    let _ = sender.send(Event::Said(name.clone(), message));
                }
            }
            let code = child.wait().ok().and_then(|status| status.code());
            let _ = sender.send(Event::Closed(name, code));
        })?;
        Ok(input)
    }

    fn closed(&mut self, name: &str, code: Option<i32>) {
        let woken = matches!(
            self.peers.remove(name),
            Some(Peer::Connected { woken: true, .. })
        );
        match code {
            Some(0) => {
                self.forget(name);
                if woken {
                    self.connect(name);
                }
            }
            Some(NOT_INSTALLED) => self.forget(name),
            Some(OUTDATED) => match self.sources.update(name) {
                Ok(()) => self.connect(name),
                Err(error) => self.retry_later(name, &error.to_string()),
            },
            _ => self.retry_later(name, "WSL 側の Perchlet が途中で終わりました"),
        }
    }

    fn retry_later(&mut self, name: &str, reason: &str) {
        let wait = self
            .waits
            .get(name)
            .map_or(RETRY_FIRST, |wait| (*wait * 2).min(RETRY_LAST));
        self.waits.insert(name.to_owned(), wait);
        self.peers
            .insert(name.to_owned(), Peer::Retrying(Instant::now() + wait));
        let mut messages = self.hub.lost(name);
        if wait >= TROUBLED_AT {
            messages.extend(self.hub.unreachable(name, reason));
        }
        self.tell(messages);
    }

    fn forget(&mut self, name: &str) {
        self.peers.remove(name);
        self.waits.remove(name);
        let mut messages = self.hub.reached(name);
        messages.extend(self.hub.ended(name));
        self.tell(messages);
    }

    fn pass_on(&mut self, message: &UiMessage) {
        let (UiMessage::Reply { item_id, .. } | UiMessage::Dismiss { item_id }) = message else {
            return;
        };
        let Some(name) = self.hub.source_of_item(item_id) else {
            return;
        };
        if let Some(Peer::Connected { input, .. }) = self.peers.get_mut(name)
            && let Ok(mut line) = serde_json::to_vec(message)
        {
            line.push(b'\n');
            // 書けなければ接続も閉じるので、つなぎ直しに任せる。
            let _ = input.write_all(&line).and_then(|()| input.flush());
        }
    }
}
