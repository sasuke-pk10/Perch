//! `perch wrap`。準備のどこで失敗しても、本物の CLI をそのまま起動する。

use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read},
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, ExitCode},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use perch_proto::{Body, Cli};
use serde_json::{Map, Value};

use crate::{
    control,
    hook::{self, Notice},
    pty::{self, RawMode},
    relay::{Relay, Signals},
    screen::{Screen, Size},
    session::Tracker,
    setup,
    signal::{self, Signal},
    transcript,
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

fn cli_of(command: &[OsString]) -> Option<Cli> {
    match Path::new(&command[0]).file_name()?.to_str()? {
        "claude" => Some(Cli::Claude),
        "agy" => Some(Cli::Antigravity),
        "codex" => Some(Cli::Codex),
        "kiro-cli" => Some(Cli::Kiro),
        _ => None,
    }
}

/// 対話しない使い方は、質問も待ちも起きないので包まない。
fn is_headless(command: &[OsString]) -> bool {
    let flags: &[&str] = match cli_of(command) {
        Some(Cli::Claude | Cli::Antigravity) => &["-p", "--print"],
        Some(Cli::Codex) => &["exec", "e"],
        Some(Cli::Kiro) => &["--no-interactive"],
        None => &[],
    };
    command[1..]
        .iter()
        .any(|arg| flags.iter().any(|flag| arg == flag))
}

/// Claude Code には、設定ファイルを変えずに起動時の引数で Hook を渡す。
/// 利用者自身の `--settings` を読めなければ、そちらを優先して Hook はあきらめる。
fn with_hooks(command: &[OsString], cli: Option<Cli>) -> (Vec<OsString>, bool) {
    let hooked = (cli == Some(Cli::Claude))
        .then(|| claude_with_hooks(command))
        .flatten();
    match hooked {
        Some(hooked) => (hooked, true),
        None => (command.to_vec(), false),
    }
}

fn claude_with_hooks(command: &[OsString]) -> Option<Vec<OsString>> {
    let program = std::env::current_exe().ok()?;
    let mut settings = signal::claude_settings(program.to_str()?);
    let mut args = command[1..].to_vec();
    let own = args.iter().position(|arg| {
        arg == "--settings"
            || arg
                .to_str()
                .is_some_and(|arg| arg.starts_with("--settings="))
    });
    if let Some(at) = own {
        let value = match args.remove(at).to_str()?.split_once('=') {
            Some((_, value)) => value.to_owned(),
            None if at < args.len() => args.remove(at).to_str()?.to_owned(),
            None => return None,
        };
        settings = merge_hooks(read_settings(&value)?, &settings)?;
    }
    let mut hooked = vec![
        command[0].clone(),
        "--settings".into(),
        settings.to_string().into(),
    ];
    hooked.append(&mut args);
    Some(hooked)
}

fn read_settings(value: &str) -> Option<Value> {
    if value.trim_start().starts_with('{') {
        serde_json::from_str(value).ok()
    } else {
        serde_json::from_slice(&std::fs::read(value).ok()?).ok()
    }
}

fn merge_hooks(mut own: Value, ours: &Value) -> Option<Value> {
    let hooks = own
        .as_object_mut()?
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()?;
    for (event, added) in ours["hooks"].as_object()? {
        hooks
            .entry(event)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()?
            .extend(added.as_array()?.iter().cloned());
    }
    Some(own)
}

fn hear(tracker: &Tracker, notices: &Receiver<Notice>) {
    for Notice { cli, event } in notices {
        // エージェントが別の CLI を呼び出した時の知らせは、このセッションのものではない。
        if tracker.cli() != Some(cli) {
            continue;
        }
        let Some(signal) = signal::read(cli, &event) else {
            continue;
        };
        let transcript = match &signal {
            Signal::Asked(ask) => ask.transcript.clone(),
            _ => None,
        };
        if let Some((item, path)) = tracker.apply(signal).zip(transcript) {
            let tracker = tracker.clone();
            let _ = thread::Builder::new().spawn(move || add_words(&tracker, &item, &path));
        }
    }
}

/// 会話記録は遅れて書かれるので、直前の説明が現れるまで少し待つ。
fn add_words(tracker: &Tracker, item: &str, path: &Path) {
    for _ in 0..10 {
        if let Ok(Some(words)) = transcript::words_before_question(path) {
            tracker.set_body(item, Body::Markdown { text: words });
            return;
        }
        thread::sleep(Duration::from_millis(200));
    }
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
    tracker: Tracker,
    sockets: [control::Socket; 2],
    inbox: crate::relay::Inbox,
    signals: Signals,
}

fn start(command: &[OsString]) -> io::Result<Session> {
    let size = pty::size_of(1).unwrap_or(Size { rows: 24, cols: 80 });
    let settings = pty::settings_of(0)?;
    let id = new_id()?;
    let screen = Screen::start(size)?;
    let cli = cli_of(command);
    let cwd = std::env::current_dir()?;
    let (command, hooked) = with_hooks(command, cli);
    let tracker = Tracker::new(&id, cli, &cwd, !hooked);
    let dir = control::runtime_dir()?;
    let (notices, received) = mpsc::channel();
    let hook_socket = hook::listen(dir.join(format!("{id}.hook")), notices)?;
    let hearer = tracker.clone();
    thread::Builder::new().spawn(move || hear(&hearer, &received))?;
    let env_socket = hook_socket.path.clone();
    let (socket, inbox) = control::serve(
        dir.join(format!("{id}.sock")),
        screen.clone(),
        tracker.clone(),
    )?;
    if cli.is_some() {
        thread::Builder::new().spawn(setup::wake)?;
    }
    let signals = Signals::listen()?;
    let terminal = RawMode::enable(0)?;
    let env = [(SESSION_ID, id.into()), (SOCKET, env_socket.into())];
    let child = pty::spawn(&command, &env, size, Some(&settings), pty::is_terminal(2))?;
    Ok(Session {
        child,
        terminal,
        screen,
        tracker,
        sockets: [socket, hook_socket],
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
            tracker,
            sockets,
            inbox,
            signals,
        } = self;
        let announce = || tracker.submitted();
        let code = Relay::new(&child, &terminal, &screen, &announce).run(inbox, signals);
        drop(terminal);
        drop(sockets);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn hooked(args: &[&str]) -> Option<Vec<String>> {
        let command: Vec<OsString> = args.iter().map(Into::into).collect();
        Some(
            claude_with_hooks(&command)?
                .into_iter()
                .map(|arg| arg.into_string().unwrap())
                .collect(),
        )
    }

    #[test]
    fn 利用者の設定と_hook_を残したまま足す() {
        let own = r#"{"model":"opus","hooks":{"Stop":[{"hooks":[]}]}}"#;
        for args in [
            vec!["claude", "--settings", own, "続き"],
            vec!["claude", &format!("--settings={own}"), "続き"],
        ] {
            let args = hooked(&args).unwrap();
            assert_eq!((args.len(), args[3].as_str()), (4, "続き"));
            let settings: Value = serde_json::from_str(&args[2]).unwrap();
            assert_eq!(settings["model"], "opus");
            assert_eq!(settings["hooks"]["Stop"].as_array().unwrap().len(), 2);
            assert_eq!(
                settings["hooks"]["StopFailure"].as_array().unwrap().len(),
                1
            );
        }
    }

    #[test]
    fn 利用者の設定を読めなければ手を加えない() {
        assert_eq!(hooked(&["claude", "--settings", "/ない/設定.json"]), None);
        assert_eq!(hooked(&["claude", "--settings"]), None);
    }
}
