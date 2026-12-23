//! `perch wrap`。準備のどこで失敗しても、本物の CLI をそのまま起動する。

use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read},
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, ExitCode},
};

use crate::{
    control::{self, Submissions},
    pty::{self, RawMode},
    relay::{Relay, Signals},
    screen::{Screen, Size},
};

pub const SESSION_ID: &str = "PERCH_SESSION_ID";
pub const SOCKET: &str = "PERCH_SOCKET";

pub fn run(command: &[OsString]) -> ExitCode {
    if !should_wrap(command) {
        return exec(command);
    }
    // 端末は CLI が描画中なので、内部の異常を画面へ書かない。
    std::panic::set_hook(Box::new(|_| {}));
    match start(command) {
        Ok(session) => session.relay(),
        Err(_) => exec(command),
    }
}

fn should_wrap(command: &[OsString]) -> bool {
    let off = std::env::var_os("PERCH_OFF").is_some_and(|value| !value.is_empty() && value != "0");
    !off && pty::is_terminal(0) && pty::is_terminal(1) && !is_headless(command)
}

/// 対話しない使い方は、質問も待ちも起きないので包まない。
fn is_headless(command: &[OsString]) -> bool {
    let name = Path::new(&command[0])
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let flags: &[&str] = match name {
        "claude" | "agy" => &["-p", "--print"],
        "codex" => &["exec", "e"],
        "kiro-cli" => &["--no-interactive"],
        _ => &[],
    };
    command[1..]
        .iter()
        .any(|arg| flags.iter().any(|flag| arg == flag))
}

fn exec(command: &[OsString]) -> ExitCode {
    let error = Command::new(&command[0])
        .args(&command[1..])
        .env_remove(SESSION_ID)
        .env_remove(SOCKET)
        .exec();
    eprintln!("{}: {error}", command[0].to_string_lossy());
    ExitCode::from(if error.kind() == io::ErrorKind::NotFound {
        127
    } else {
        126
    })
}

struct Session {
    child: pty::Child,
    terminal: RawMode,
    screen: Screen,
    submissions: Submissions,
    socket: control::Socket,
    inbox: crate::relay::Inbox,
    signals: Signals,
}

fn start(command: &[OsString]) -> io::Result<Session> {
    let size = pty::size_of(1).unwrap_or(Size { rows: 24, cols: 80 });
    let settings = pty::settings_of(0)?;
    let id = new_id()?;
    let screen = Screen::start(size)?;
    let submissions = Submissions::default();
    let path = control::runtime_dir()?.join(format!("{id}.sock"));
    let (socket, inbox) = control::serve(path, screen.clone(), submissions.clone())?;
    let signals = Signals::listen()?;
    let terminal = RawMode::enable(0)?;
    let env = [
        (SESSION_ID, id.into()),
        (SOCKET, socket.path.clone().into()),
    ];
    let child = pty::spawn(command, &env, size, Some(&settings), pty::is_terminal(2))?;
    Ok(Session {
        child,
        terminal,
        screen,
        submissions,
        socket,
        inbox,
        signals,
    })
}

impl Session {
    fn relay(self) -> ExitCode {
        let Self {
            child,
            terminal,
            screen,
            submissions,
            socket,
            inbox,
            signals,
        } = self;
        let announce = || submissions.announce();
        let code = Relay::new(&child, &terminal, &screen, &announce).run(inbox, signals);
        drop(terminal);
        drop(socket);
        match code {
            Ok(code) => ExitCode::from(code),
            Err(error) => {
                pty::signal(&child, libc::SIGHUP);
                eprintln!("perch: 端末の中継が止まりました: {error}");
                ExitCode::FAILURE
            }
        }
    }
}

fn new_id() -> io::Result<String> {
    let mut bytes = [0; 8];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}
