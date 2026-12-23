//! 同じ利用者の perch どうしが使う口。1行に1つの JSON を交わす。

use std::{
    fs, io,
    io::{BufRead, BufReader, Write},
    iter,
    net::Shutdown,
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use perch_proto::{Answer, Cli, DeliveryOutcome, Item, ItemDetail, TerminalKey, UiMessage};
use serde::{Deserialize, Serialize};

use crate::{
    dialog,
    drive::{self, Console},
    inject::{self, Step},
    menu::{is_asking, kiro_asks},
    relay::{Inbox, Injection, Outcome},
    screen::{Screen, Snapshot},
    session::Tracker,
};

/// 中継側がこの時間で必ず見切るので、待つ側はそれより長く待つ。
const WRITE_BY: Duration = Duration::from_secs(4);
const ANSWER_WITHIN: Duration = Duration::from_secs(5);
const ARRIVES_WITHIN: Duration = Duration::from_secs(4);
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// 音が鳴ってから、完了や質問の知らせが届くまでの猶予。
const REASON_WITHIN: Duration = Duration::from_millis(1500);
/// 予告のあった承認を読み取れないまま選択肢が出続けたら、形が変わったものとして知らせる。
const UNREAD_FOR: Duration = Duration::from_secs(2);

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Request {
    Text {
        text: String,
        submit: bool,
    },
    Key {
        key: TerminalKey,
    },
    Screen,
    /// 以後はこの接続で、`AgentMessage` を受け取り `UiMessage` を送る。
    Attach,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Reply {
    Written,
    /// 書き込みを始めたが、終わりを確かめられなかった。送り直すと二重になりうる。
    Unconfirmed,
    /// 1文字も書き込んでいない。
    Refused {
        reason: Refusal,
    },
    Screen {
        rows: Vec<String>,
        lossy: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    DraftInTerminal,
    /// CLI が複数行の貼り付けを受け取れる状態にない。
    CannotPaste,
    /// 画面を読めない、または書き込める状態にならなかった。
    Unavailable,
    BadRequest,
}

#[derive(Clone)]
struct Service {
    screen: Screen,
    injections: Sender<Injection>,
    wake: Arc<UnixStream>,
    tracker: Tracker,
    /// 返答は1つずつ書き込む。
    hand: Arc<Mutex<()>>,
    choosing: Arc<AtomicBool>,
}

/// 待ち受けている間だけ存在するソケット。
pub struct Socket {
    pub path: PathBuf,
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn serve(
    path: PathBuf,
    screen: Screen,
    rings: Receiver<()>,
    tracker: Tracker,
) -> io::Result<(Socket, Inbox)> {
    let listener = UnixListener::bind(&path)?;
    let socket = Socket { path };
    fs::set_permissions(&socket.path, fs::Permissions::from_mode(0o600))?;
    let (injections, received) = mpsc::channel();
    let (wake, woken) = UnixStream::pair()?;
    wake.set_nonblocking(true)?;
    woken.set_nonblocking(true)?;
    let service = Service {
        screen,
        injections,
        wake: Arc::new(wake),
        tracker,
        hand: Arc::default(),
        choosing: Arc::default(),
    };
    let choosing = service.choosing.clone();
    let watcher = service.clone();
    thread::Builder::new().spawn(move || watcher.watch_dialogs())?;
    let ears = service.clone();
    thread::Builder::new().spawn(move || ears.hear_rings(&rings))?;
    thread::Builder::new().spawn(move || {
        for stream in listener.incoming().flatten() {
            let service = service.clone();
            // スレッドを作れなければ、この接続だけをあきらめる。
            let _ = thread::Builder::new().spawn(move || service.talk(stream));
        }
    })?;
    Ok((
        socket,
        Inbox {
            injections: received,
            wake: woken,
            choosing,
        },
    ))
}

impl Service {
    fn talk(&self, stream: UnixStream) -> io::Result<()> {
        let mut output = stream.try_clone()?;
        let mut lines = BufReader::new(stream).lines();
        while let Some(line) = lines.next() {
            let reply = match serde_json::from_str(&line?) {
                Ok(Request::Attach) => return self.attach(output, lines),
                Ok(Request::Screen) => match self.screen.snapshot() {
                    Some(seen) => Reply::Screen {
                        rows: seen.rows,
                        lossy: seen.lossy,
                    },
                    None => refused(Refusal::Unavailable),
                },
                Ok(Request::Text { text, submit }) => match self.screen.snapshot() {
                    Some(seen) => match inject::text(&text, submit, seen.modes) {
                        Ok(steps) => self.write(steps, true),
                        Err(inject::CannotPaste) => refused(Refusal::CannotPaste),
                    },
                    None => refused(Refusal::Unavailable),
                },
                Ok(Request::Key { key }) => match self.screen.snapshot() {
                    Some(seen) => self.write(inject::key(key, seen.modes), false),
                    None => refused(Refusal::Unavailable),
                },
                Err(_) => refused(Refusal::BadRequest),
            };
            send(&mut output, &reply)?;
        }
        Ok(())
    }

    fn attach(
        &self,
        mut output: UnixStream,
        lines: impl Iterator<Item = io::Result<String>>,
    ) -> io::Result<()> {
        let closing = output.try_clone()?;
        let (snapshot, changes) = self.tracker.attach();
        thread::Builder::new().spawn(move || {
            for message in iter::once(snapshot).chain(changes) {
                if send(&mut output, &message).is_err() {
                    return;
                }
            }
        })?;
        for line in lines.map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(UiMessage::Reply {
                    reply_id,
                    item_id,
                    answer,
                }) => {
                    let service = self.clone();
                    thread::Builder::new()
                        .spawn(move || service.reply(reply_id, &item_id, &answer))?;
                }
                Ok(UiMessage::Dismiss { item_id }) => self.tracker.dismiss(&item_id),
                Ok(UiMessage::Jump { .. }) | Err(_) => {}
            }
        }
        closing.shutdown(Shutdown::Both)
    }

    fn reply(&self, reply_id: String, item_id: &str, answer: &Answer) {
        let _turn = self.hand.lock();
        let Some((cli, mut item)) = self.tracker.cli().zip(self.tracker.begin_reply(item_id))
        else {
            self.tracker.refuse_reply(item_id, reply_id);
            return;
        };
        let mut answer = answer.clone();
        if self.tracker.is_left(item_id)
            && let (ItemDetail::Question { questions }, Answer::Selections { selections }) =
                (&item.detail, &answer)
        {
            answer = Answer::Text {
                text: drive::in_words(questions, selections),
            };
            item.detail = ItemDetail::Done;
        }
        let answer = &answer;
        // 待ちは、決めるキーを送って画面が進んだら終わったとみなす。
        let done = match answer {
            Answer::Key { key, .. } => matches!(key, TerminalKey::Enter | TerminalKey::Escape),
            _ => true,
        };
        let by_screen = item.detail == ItemDetail::Waiting || matches!(answer, Answer::Key { .. });
        let rivals = self.tracker.others(item_id);
        let prompts = self.tracker.prompts();
        let outcome = match drive::answer(self, cli, &item, &rivals, answer) {
            Err(outcome) => outcome,
            Ok(()) if by_screen => DeliveryOutcome::Delivered,
            Ok(()) if self.has_arrived(cli, &item, answer, prompts) => DeliveryOutcome::Delivered,
            Ok(()) => DeliveryOutcome::Unconfirmed,
        };
        // 次のキーを、古い画面の写しを見て選ばせない。
        if by_screen && let Some(seen) = self.screen.snapshot() {
            self.tracker.refresh(&seen.rows);
        }
        self.tracker.finish_reply(item_id, reply_id, outcome, done);
    }

    /// CLI が受け取った証拠を待つ。
    fn has_arrived(&self, cli: Cli, item: &Item, answer: &Answer, prompts: u64) -> bool {
        if matches!(answer, Answer::Text { .. }) {
            return self.tracker.wait_for_prompt(prompts, ARRIVES_WITHIN);
        }
        let until = Instant::now() + ARRIVES_WITHIN;
        while Instant::now() < until {
            let left_screen = self
                .screen
                .snapshot()
                .is_some_and(|seen| !drive::is_shown(cli, item, &seen.rows));
            if left_screen || self.tracker.is_settled(&item.id) {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }

    fn watch_dialogs(&self) {
        let Some(cli) = self.tracker.cli() else {
            return;
        };
        let by_screen = drive::reads_screen(cli);
        let mut unread_since = None;
        let mut told = false;
        loop {
            if !by_screen {
                if !self.tracker.is_needed() {
                    self.choosing.store(false, Ordering::Relaxed);
                }
                self.tracker.wait_until_needed();
            }
            if let Some(seen) = self.screen.snapshot() {
                let choosing = is_asking(&seen.rows);
                self.choosing.store(choosing, Ordering::Relaxed);
                self.tracker.refresh(&seen.rows);
                if by_screen {
                    let dialog = drive::read_dialog(cli, &seen.rows);
                    // Kiro は音を鳴らさないので、予告がなくても画面で気づく。
                    let is_waiting = choosing && self.tracker.expects() || kiro_asks(&seen.rows);
                    if is_waiting && dialog.is_none() {
                        let since = *unread_since.get_or_insert_with(Instant::now);
                        if !told && since.elapsed() >= UNREAD_FOR {
                            told = true;
                            self.tracker
                                .call(self.tracker.heard(), "", seen.rows.clone());
                        }
                    } else {
                        (unread_since, told) = (None, false);
                    }
                    self.tracker
                        .show_dialog(dialog, |item| drive::is_shown(cli, item, &seen.rows));
                }
                self.tracker.look(Instant::now(), |item| {
                    drive::is_shown(cli, item, &seen.rows)
                });
            }
            thread::sleep(LOOK_EVERY);
        }
    }

    fn hear_rings(&self, rings: &Receiver<()>) {
        // Claude Code は、待ちも完了も Hook で分かる。
        let cli = self.tracker.cli().filter(|cli| *cli != Cli::Claude);
        while rings.recv().is_ok() {
            let Some(cli) = cli else {
                continue;
            };
            let before = self.tracker.heard();
            thread::sleep(REASON_WITHIN);
            while rings.try_recv().is_ok() {}
            if let Some(seen) = self.screen.snapshot()
                // 中身を読める承認や質問は、`watch_dialogs` が知らせる。
                && drive::read_dialog(cli, &seen.rows).is_none()
                && !dialog::is_awaiting_helper(&seen.rows, self.tracker.is_paused())
            {
                self.tracker.call(before, "", seen.rows);
            }
        }
    }

    fn write(&self, steps: Vec<Step>, keep_draft: bool) -> Reply {
        let (reply, outcome) = mpsc::channel();
        if self
            .injections
            .send(Injection {
                steps,
                keep_draft,
                write_by: Instant::now() + WRITE_BY,
                reply,
            })
            .is_err()
        {
            return refused(Refusal::Unavailable);
        }
        let _ = (&*self.wake).write(&[1]);
        match outcome.recv_timeout(ANSWER_WITHIN) {
            Ok(Outcome::Written) => Reply::Written,
            Ok(Outcome::DraftInTerminal) => refused(Refusal::DraftInTerminal),
            Ok(Outcome::NotStarted) => refused(Refusal::Unavailable),
            Ok(Outcome::Unfinished) | Err(_) => Reply::Unconfirmed,
        }
    }
}

impl Console for Service {
    fn look(&self) -> Option<Snapshot> {
        self.screen.snapshot()
    }

    fn write(&self, steps: Vec<Step>, keep_draft: bool) -> Reply {
        Service::write(self, steps, keep_draft)
    }
}

fn refused(reason: Refusal) -> Reply {
    Reply::Refused { reason }
}

fn send(output: &mut UnixStream, reply: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(reply)?;
    line.push(b'\n');
    output.write_all(&line)
}

/// ソケットの置き場所。`wsl.exe` から直接起動した `bridge` には XDG_RUNTIME_DIR が渡らないので、
/// どちらからも同じ場所になるホームの下に置く。ほかの利用者が触れる場所なら使わない。
pub fn runtime_dir() -> io::Result<PathBuf> {
    let env = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let dir = env("PERCH_RUNTIME_DIR")
        .or_else(|| env("HOME").map(|home| home.join(".local/state/perch/run")))
        .ok_or_else(|| io::Error::other("ソケットの置き場所が決まりません"))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    ensure_private(&dir)?;
    Ok(dir)
}

fn ensure_private(dir: &Path) -> io::Result<()> {
    let info = fs::metadata(dir)?;
    if info.uid() == unsafe { libc::geteuid() } && info.mode() & 0o077 == 0 {
        Ok(())
    } else {
        Err(io::Error::other(
            "ソケットの置き場所をほかの利用者も使えます",
        ))
    }
}
