//! 本物の疑似端末の中で `perch wrap` を動かす。

#![allow(dead_code, reason = "テストごとに使う部分が違う")]

use std::{
    ffi::{CString, OsString},
    fs,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::PathBuf,
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use perch_agent::{
    pty::{self, Change},
    screen::Size,
};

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
