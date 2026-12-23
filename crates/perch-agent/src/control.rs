//! 同じ利用者の perch どうしが使う口。1行に1つの JSON を交わす。

use std::{
    fs, io,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use perch_proto::TerminalKey;
use serde::{Deserialize, Serialize};

use crate::{
    inject::{self, Step},
    relay::{Inbox, Injection, Outcome},
    screen::Screen,
};

/// 中継側がこの時間で必ず見切るので、待つ側はそれより長く待つ。
const WRITE_BY: Duration = Duration::from_secs(4);
const ANSWER_WITHIN: Duration = Duration::from_secs(5);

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
    /// 以後、利用者が端末で送信するたびに `Submitted` を受け取る。
    Watch,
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
    Submitted,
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

/// 利用者の送信を、聞いている相手へ配る。
#[derive(Clone, Default)]
pub struct Submissions(Arc<Mutex<Vec<Sender<()>>>>);

impl Submissions {
    pub fn announce(&self) {
        if let Ok(mut listeners) = self.0.lock() {
            listeners.retain(|listener| listener.send(()).is_ok());
        }
    }

    fn listen(&self) -> Receiver<()> {
        let (sender, receiver) = mpsc::channel();
        if let Ok(mut listeners) = self.0.lock() {
            listeners.push(sender);
        }
        receiver
    }
}

#[derive(Clone)]
struct Service {
    screen: Screen,
    injections: Sender<Injection>,
    wake: Arc<UnixStream>,
    submissions: Submissions,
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
    submissions: Submissions,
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
        submissions,
    };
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
        },
    ))
}

impl Service {
    fn talk(&self, stream: UnixStream) -> io::Result<()> {
        let mut output = stream.try_clone()?;
        for line in BufReader::new(stream).lines() {
            let reply = match serde_json::from_str(&line?) {
                Ok(Request::Watch) => {
                    for () in self.submissions.listen() {
                        send(&mut output, &Reply::Submitted)?;
                    }
                    return Ok(());
                }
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

fn refused(reason: Refusal) -> Reply {
    Reply::Refused { reason }
}

fn send(output: &mut UnixStream, reply: &Reply) -> io::Result<()> {
    let mut line = serde_json::to_vec(reply)?;
    line.push(b'\n');
    output.write_all(&line)
}

/// ソケットの置き場所。ほかの利用者が触れる場所なら使わない。
pub fn runtime_dir() -> io::Result<PathBuf> {
    let env = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let dir = env("PERCH_RUNTIME_DIR")
        .or_else(|| {
            env("XDG_RUNTIME_DIR")
                .filter(|dir| dir.is_dir())
                .map(|dir| dir.join("perch"))
        })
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
