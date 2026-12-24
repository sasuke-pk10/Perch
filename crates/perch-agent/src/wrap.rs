//! `perch wrap`。準備のどこで失敗しても、本物の CLI をそのまま起動する。

use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read},
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, ExitCode, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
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

/// 起動時に Hook を渡して動くことを確かめた、最も古い版。
const CODEX_WITH_HOOKS: (u32, u32) = (0, 163);
const DRAWN_WITHIN: Duration = Duration::from_millis(700);
const RESUMES_WITHIN: Duration = Duration::from_millis(1000);
const VERSION_WITHIN: Duration = Duration::from_secs(2);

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

/// 設定ファイルを変えずに、起動時の引数で Hook を渡す。2つ目の値は、最初の Hook を待つか。
/// Claude Code で利用者自身の `--settings` を読めなければ、そちらを優先して Hook はあきらめる。
fn with_hooks(command: &[OsString], cli: Option<Cli>) -> (Vec<OsString>, bool) {
    let hooked = match cli {
        Some(Cli::Claude) => claude_with_hooks(command).map(|command| (command, true)),
        // 利用者が認めるまで Hook は動かないので、待たずに現す。
        Some(Cli::Codex) => codex_with_hooks(command).map(|command| (command, false)),
        _ => None,
    };
    hooked.unwrap_or_else(|| (command.to_vec(), false))
}

/// 利用者の `-c` が後に来るので、同じ項目なら利用者の指定が勝つ。
fn codex_with_hooks(command: &[OsString]) -> Option<Vec<OsString>> {
    if !knows_codex_hooks(&command[0]) {
        return None;
    }
    let program = std::env::current_exe().ok()?;
    let mut hooked = vec![command[0].clone()];
    for value in signal::codex_overrides(program.to_str()?) {
        hooked.extend(["-c".into(), value.into()]);
    }
    hooked.extend_from_slice(&command[1..]);
    Some(hooked)
}

/// Hook の形が違う古い版に渡すと起動できなくなりうるので、確かめた版からだけ渡す。
fn knows_codex_hooks(program: &OsString) -> bool {
    let Ok(mut child) = Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let until = Instant::now() + VERSION_WITHIN;
    while !matches!(child.try_wait(), Ok(Some(_))) {
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let mut output = String::new();
    child
        .stdout
        .take()
        .is_some_and(|mut stdout| stdout.read_to_string(&mut output).is_ok())
        && codex_version(&output).is_some_and(|version| version >= CODEX_WITH_HOOKS)
}

fn codex_version(output: &str) -> Option<(u32, u32)> {
    let mut parts = output.split_whitespace().last()?.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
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

fn hear(tracker: &Tracker, screen: &Screen, notices: &Receiver<Notice>) {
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
        let waits = match &signal {
            Signal::Waits { summary } => Some(summary.clone()),
            _ => None,
        };
        let is_silent =
            matches!(&signal, Signal::Finished { message } if message.trim().is_empty());
        let may_end = matches!(
            &signal,
            Signal::Paused | Signal::HelperStopped { .. } | Signal::TimerEnded { .. }
        );
        let added = tracker.apply(signal);
        if let Some(summary) = waits {
            let (tracker, screen, before) = (tracker.clone(), screen.clone(), tracker.heard());
            let _ = thread::Builder::new().spawn(move || {
                // 自動で認められるものを知らせず、質問を描き終えた画面を写す。
                thread::sleep(DRAWN_WITHIN);
                if let Some(seen) = screen.snapshot() {
                    tracker.call(before, &summary, seen.rows);
                }
            });
        }
        if may_end {
            let (tracker, screen, before) = (tracker.clone(), screen.clone(), tracker.heard());
            let _ = thread::Builder::new().spawn(move || {
                // 手伝いの結果を受けて、メインがすぐ続きを始めることがある。
                thread::sleep(RESUMES_WITHIN);
                let ended = tracker.finish_paused(before);
                if let Some((item, seen)) = ended.zip(screen.snapshot()) {
                    tracker.set_body(&item, Body::Screen { rows: seen.rows });
                }
            });
        }
        if is_silent && let Some((item, seen)) = added.as_ref().zip(screen.snapshot()) {
            tracker.set_body(item, Body::Screen { rows: seen.rows });
        }
        if let Some((item, path)) = added.zip(transcript) {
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
    let (screen, rings) = Screen::start(size)?;
    let cli = cli_of(command);
    let cwd = std::env::current_dir()?;
    let (command, hooked) = with_hooks(command, cli);
    let tracker = Tracker::new(&id, cli, &cwd, !hooked);
    let dir = control::runtime_dir()?;
    let (notices, received) = mpsc::channel();
    let hook_socket = hook::listen(dir.join(format!("{id}.hook")), notices)?;
    let (hearer, seen) = (tracker.clone(), screen.clone());
    thread::Builder::new().spawn(move || hear(&hearer, &seen, &received))?;
    let env_socket = hook_socket.path.clone();
    let (socket, inbox) = control::serve(
        dir.join(format!("{id}.sock")),
        screen.clone(),
        rings,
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
    fn 確かめた版からだけ_codex_に_hook_を渡す() {
        assert_eq!(codex_version("codex-cli 0.163.0\n"), Some((0, 163)));
        assert!(codex_version("codex-cli 0.99.1").unwrap() < CODEX_WITH_HOOKS);
        assert!(codex_version("codex-cli 1.0.0-alpha.1").unwrap() > CODEX_WITH_HOOKS);
        assert_eq!(codex_version("codex"), None);
    }

    #[test]
    fn 利用者の設定を読めなければ手を加えない() {
        assert_eq!(hooked(&["claude", "--settings", "/ない/設定.json"]), None);
        assert_eq!(hooked(&["claude", "--settings"]), None);
    }
}
