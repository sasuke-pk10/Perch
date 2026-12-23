//! 本物の疑似端末の中で `perch wrap` を動かす。

#![allow(dead_code, reason = "テストごとに使う部分が違う")]

use std::{
    cell::RefCell,
    collections::VecDeque,
    ffi::{CString, OsString},
    fs,
    io::{BufRead, BufReader, Write},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

use perch_agent::{
    pty::{self, Change},
    screen::Size,
};
use perch_proto::{AgentMessage, Answer, DeliveryOutcome, Item, UiMessage};

pub const PATIENCE: Duration = Duration::from_secs(10);

pub struct Terminal {
    pub child: pty::Child,
    seen: Arc<Mutex<Vec<u8>>>,
    pub dir: PathBuf,
}

impl Terminal {
    pub fn open(command: &[&str], env: &[(&str, &str)]) -> Self {
        // 裏で動かしたテストは SIGINT を無視する設定を受け継ぎ、sh の trap が効かない。
        unsafe { libc::signal(libc::SIGINT, libc::SIG_DFL) };
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("perch-{}-{count}", std::process::id()));
        let mut full: Vec<OsString> = vec![env!("CARGO_BIN_EXE_perch").into(), "wrap".into()];
        full.extend(command.iter().map(Into::into));
        let mut vars = vec![
            ("PERCH_RUNTIME_DIR", dir.clone().into_os_string()),
            ("PERCH_OFF", "".into()),
            ("PERCH_WAKE_DIR", "/nonexistent".into()),
        ];
        vars.extend(env.iter().map(|(name, value)| (*name, value.into())));
        Self::watch(
            pty::spawn(&full, &vars, Size { rows: 24, cols: 80 }, None, true).unwrap(),
            dir,
        )
    }

    /// シェルを挟まず、端末アプリが直接 perch を起動した状態。
    pub fn without_shell(script: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("perch-{}-direct", std::process::id()));
        let command = [
            "/usr/bin/env",
            "PERCH_OFF=",
            &format!("PERCH_RUNTIME_DIR={}", dir.display()),
            env!("CARGO_BIN_EXE_perch"),
            "wrap",
            "sh",
            "-c",
            script,
        ]
        .map(|arg| CString::new(arg).unwrap());
        let mut args: Vec<_> = command.iter().map(|arg| arg.as_ptr()).collect();
        args.push(ptr::null());
        let mut master = -1;
        let pid = unsafe {
            libc::forkpty(
                &mut master,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if pid == 0 {
            unsafe {
                libc::execv(args[0], args.as_ptr());
                libc::_exit(127);
            }
        }
        assert!(pid > 0);
        let master = unsafe { OwnedFd::from_raw_fd(master) };
        Self::watch(pty::Child { pid, master }, dir)
    }

    pub fn watch(child: pty::Child, dir: PathBuf) -> Self {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (fd, sink) = (child.master.try_clone().unwrap(), seen.clone());
        thread::spawn(move || {
            let mut buffer = [0; 65536];
            while let Ok(count @ 1..) = pty::read(fd.as_raw_fd(), &mut buffer) {
                sink.lock().unwrap().extend(&buffer[..count]);
            }
        });
        Self { child, seen, dir }
    }

    pub fn sh(script: &str) -> Self {
        Self::open(&["sh", "-c", script], &[])
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.seen.lock().unwrap()).into_owned()
    }

    pub fn wait_for(&self, what: &str) {
        until(|| self.text().contains(what).then_some(()))
            .unwrap_or_else(|| panic!("「{what}」が出ない: {}", self.text()));
    }

    pub fn type_in(&self, text: &str) {
        assert_eq!(
            pty::write(self.child.master.as_raw_fd(), text.as_bytes()).unwrap(),
            text.len()
        );
    }

    pub fn change(&self) -> Change {
        until(|| pty::poll_child(self.child.pid).unwrap())
            .unwrap_or_else(|| panic!("終わらない: {}", self.text()))
    }

    pub fn exit_code(&self) -> u8 {
        match self.change() {
            Change::Exited(code) => code,
            Change::Stopped => panic!("止まっている"),
        }
    }

    /// 起動した perch の、種類ごとのソケット。
    pub fn socket(&self, kind: &str) -> PathBuf {
        until(|| {
            fs::read_dir(&self.dir)
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .find(|path| path.extension().is_some_and(|found| found == kind))
        })
        .expect("ソケットがない")
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        pty::signal(&self.child, libc::SIGHUP);
        pty::signal(&self.child, libc::SIGCONT);
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub fn until<T>(mut check: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        if let Some(value) = check() {
            return Some(value);
        }
        thread::sleep(Duration::from_millis(10));
    }
    None
}

/// 画面側の代わりに `perch bridge` とやり取りする。
pub struct Screen {
    pub bridge: Child,
    pub input: Option<ChildStdin>,
    pub messages: Receiver<AgentMessage>,
    early: RefCell<VecDeque<AgentMessage>>,
}

impl Screen {
    pub fn open(dir: &Path) -> Self {
        let mut bridge = Command::new(env!("CARGO_BIN_EXE_perch"))
            .arg("bridge")
            .env("PERCH_RUNTIME_DIR", dir)
            .env("PERCH_BRIDGE_GRACE_MS", "300")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (sender, messages) = mpsc::channel();
        let output = BufReader::new(bridge.stdout.take().unwrap());
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                let _ = sender.send(serde_json::from_str(&line).unwrap());
            }
        });
        Self {
            input: bridge.stdin.take(),
            bridge,
            messages,
            early: RefCell::default(),
        }
    }

    pub fn wait<T>(&self, mut wanted: impl FnMut(AgentMessage) -> Option<T>) -> T {
        let deadline = Instant::now() + PATIENCE;
        let mut passed = Vec::new();
        while let Some(message) = self.early.borrow_mut().pop_front() {
            if let Some(found) = wanted(message) {
                return found;
            }
        }
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.messages.recv_timeout(left) {
                Ok(message) => {
                    passed.push(message.clone());
                    if let Some(found) = wanted(message) {
                        return found;
                    }
                }
                Err(_) => panic!("待っていた知らせが来ない: {passed:#?}"),
            }
        }
    }

    pub fn item(&self) -> Item {
        self.wait(|message| match message {
            AgentMessage::ItemChanged { item } => Some(item),
            _ => None,
        })
    }

    pub fn snapshot(&self) -> (usize, Vec<Item>) {
        self.wait(|message| match message {
            AgentMessage::Snapshot {
                sessions, items, ..
            } => Some((sessions.len(), items)),
            _ => None,
        })
    }

    pub fn send(&mut self, item: &Item, answer: Answer) {
        let message = UiMessage::Reply {
            reply_id: "r".into(),
            item_id: item.id.clone(),
            answer,
        };
        let line = serde_json::to_string(&message).unwrap();
        writeln!(self.input.as_mut().unwrap(), "{line}").unwrap();
    }

    pub fn reply(&mut self, item: &Item, answer: Answer) -> DeliveryOutcome {
        self.send(item, answer);
        // 次の知らせが、返答の結果より先に届くことがある。
        let mut early = VecDeque::new();
        let outcome = self.wait(|message| match message {
            AgentMessage::Delivery { outcome, .. } => Some(outcome),
            AgentMessage::ItemChanged { item: next } if next.id != item.id => {
                early.push_back(AgentMessage::ItemChanged { item: next });
                None
            }
            _ => None,
        });
        self.early.borrow_mut().extend(early);
        outcome
    }

    pub fn exit(&mut self) -> bool {
        until(|| self.bridge.try_wait().unwrap())
            .expect("bridge が終わらない")
            .success()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.bridge.kill();
        let _ = self.bridge.wait();
    }
}

/// 見えている写しを確かめて、キーを送る。
pub fn press(item: &Item, key: perch_proto::TerminalKey) -> Answer {
    let screen = match &item.body {
        Some(perch_proto::Body::Screen { rows }) => rows.clone(),
        _ => Vec::new(),
    };
    Answer::Key { key, screen }
}
