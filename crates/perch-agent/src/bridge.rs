//! `perch bridge`。すべてのセッションを束ね、標準入出力で Perch の画面側とつなぐ。

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, BufRead, BufReader, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant, SystemTime},
};

use perch_proto::{AgentMessage, Item, PROTOCOL_VERSION, Session, UiMessage};

use crate::control::{self, Request};

const SCAN_EVERY: Duration = Duration::from_millis(500);
const FIRST_SNAPSHOT_WITHIN: Duration = Duration::from_secs(1);
/// これより新しいソケットは、待ち受けを始める直前かもしれない。
const STALE_AFTER: Duration = Duration::from_secs(10);

enum Event {
    Ui(UiMessage),
    UiClosed,
    Said(String, AgentMessage),
    Left(String),
}

struct Bridge {
    dir: PathBuf,
    /// セッション ID から、そのセッションへ書く口を引く。
    peers: HashMap<String, UnixStream>,
    sender: Sender<Event>,
    events: Receiver<Event>,
}

/// セッションがなくなって `grace` が過ぎるか、画面側が閉じたら終わる。
pub fn run(grace: Duration) -> io::Result<()> {
    let (sender, events) = mpsc::channel();
    let ui = sender.clone();
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(message) = serde_json::from_str(&line) {
                let _ = ui.send(Event::Ui(message));
            }
        }
        let _ = ui.send(Event::UiClosed);
    });
    Bridge {
        dir: control::runtime_dir()?,
        peers: HashMap::new(),
        sender,
        events,
    }
    .run(grace)
}

impl Bridge {
    fn run(mut self, grace: Duration) -> io::Result<()> {
        self.scan();
        self.say_everything()?;
        if self.peers.is_empty() {
            return Ok(());
        }
        let mut empty_since = None;
        loop {
            match self.events.recv_timeout(SCAN_EVERY) {
                Ok(Event::UiClosed) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Ok(Event::Ui(message)) => self.pass_on(&message),
                Ok(Event::Said(id, message)) => self.say(&id, message)?,
                Ok(Event::Left(id)) => self.leave(&id)?,
                Err(RecvTimeoutError::Timeout) => self.scan(),
            }
            if !self.peers.is_empty() {
                empty_since = None;
            } else if empty_since.get_or_insert_with(Instant::now).elapsed() >= grace {
                self.scan();
                if self.peers.is_empty() {
                    return Ok(());
                }
            }
        }
    }

    fn scan(&mut self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            let id = path.file_stem().and_then(|id| id.to_str());
            let Some(id) = id.filter(|_| path.extension().is_some_and(|kind| kind == "sock"))
            else {
                continue;
            };
            if self.peers.contains_key(id) {
                continue;
            }
            match self.attach(id, &path) {
                Ok(stream) => drop(self.peers.insert(id.to_owned(), stream)),
                Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                    remove_if_stale(&path);
                }
                Err(_) => {}
            }
        }
    }

    fn attach(&self, id: &str, path: &Path) -> io::Result<UnixStream> {
        let mut stream = UnixStream::connect(path)?;
        send(&mut stream, &Request::Attach)?;
        let (reader, sender, id) = (stream.try_clone()?, self.sender.clone(), id.to_owned());
        thread::Builder::new().spawn(move || {
            for line in BufReader::new(reader).lines() {
                let Ok(line) = line else { break };
                if let Ok(message) = serde_json::from_str(&line) {
                    let _ = sender.send(Event::Said(id.clone(), message));
                }
            }
            let _ = sender.send(Event::Left(id));
        })?;
        Ok(stream)
    }

    /// 最初の1回は、全セッションの分をまとめて渡す。
    fn say_everything(&mut self) -> io::Result<()> {
        let (mut sessions, mut items) = (Vec::<Session>::new(), Vec::<Item>::new());
        let mut waiting: HashSet<String> = self.peers.keys().cloned().collect();
        let mut later = Vec::new();
        let until = Instant::now() + FIRST_SNAPSHOT_WITHIN;
        while !waiting.is_empty() {
            match self
                .events
                .recv_timeout(until.saturating_duration_since(Instant::now()))
            {
                Ok(Event::Said(
                    id,
                    AgentMessage::Snapshot {
                        sessions: some_sessions,
                        items: some_items,
                        ..
                    },
                )) if waiting.remove(&id) => {
                    sessions.extend(some_sessions);
                    items.extend(some_items);
                }
                Ok(event) => {
                    if let Event::Left(id) = &event {
                        waiting.remove(id);
                    }
                    later.push(event);
                }
                Err(_) => break,
            }
        }
        for event in later {
            let _ = self.sender.send(event);
        }
        print(&AgentMessage::Snapshot {
            protocol: PROTOCOL_VERSION,
            sessions,
            items,
        })
    }

    fn say(&self, id: &str, message: AgentMessage) -> io::Result<()> {
        if !self.peers.contains_key(id) {
            return Ok(());
        }
        let AgentMessage::Snapshot {
            sessions, items, ..
        } = message
        else {
            return print(&message);
        };
        for session in sessions {
            print(&AgentMessage::SessionChanged { session })?;
        }
        for item in items {
            print(&AgentMessage::ItemChanged { item })?;
        }
        Ok(())
    }

    fn leave(&mut self, id: &str) -> io::Result<()> {
        self.peers.remove(id);
        print(&AgentMessage::SessionEnded {
            session_id: id.to_owned(),
        })
    }

    fn pass_on(&mut self, message: &UiMessage) {
        let (UiMessage::Reply { item_id, .. } | UiMessage::Dismiss { item_id }) = message else {
            return;
        };
        let id = item_id.rsplit_once('-').map_or("", |(id, _)| id);
        if let Some(peer) = self.peers.get_mut(id)
            && send(peer, message).is_err()
        {
            let _ = peer.shutdown(Shutdown::Both);
        }
    }
}

fn remove_if_stale(path: &Path) {
    let age = fs::metadata(path)
        .and_then(|info| info.modified())
        .ok()
        .and_then(|at| SystemTime::now().duration_since(at).ok());
    if age.is_some_and(|age| age > STALE_AFTER) {
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(path.with_extension("hook"));
    }
}

fn print(message: &AgentMessage) -> io::Result<()> {
    send(&mut io::stdout().lock(), message)
}

fn send(output: &mut impl Write, message: &impl serde::Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    output.write_all(&line)?;
    output.flush()
}
