//! 本物の疑似端末の中で `perch wrap` を動かし、外から見える振る舞いを確かめる。

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::{
        fd::AsRawFd,
        unix::{fs::PermissionsExt, net::UnixStream},
    },
    process::Command,
    thread,
    time::Duration,
};

use perch_proto::{AgentMessage, TerminalKey};

mod common;

use common::{PATIENCE, Terminal};
use perch_agent::{
    control::{Refusal, Reply, Request},
    pty::{self, Change},
    screen::Size,
};

fn connect(terminal: &Terminal) -> Control {
    let stream = UnixStream::connect(terminal.socket("sock")).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    Control {
        replies: BufReader::new(stream.try_clone().unwrap()),
        stream,
    }
}

struct Control {
    stream: UnixStream,
    replies: BufReader<UnixStream>,
}

impl Control {
    fn send(&mut self, request: &Request) {
        writeln!(self.stream, "{}", serde_json::to_string(request).unwrap()).unwrap();
    }

    fn receive<T: serde::de::DeserializeOwned>(&mut self) -> T {
        let mut line = String::new();
        self.replies.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn ask(&mut self, request: &Request) -> Reply {
        self.send(request);
        self.receive()
    }
}

fn text(text: &str) -> Request {
    Request::Text {
        text: text.into(),
        submit: true,
    }
}

#[test]
fn 終了コードをそのまま返す() {
    assert_eq!(Terminal::sh("exit 7").exit_code(), 7);
    assert_eq!(Terminal::sh("kill -TERM $$").exit_code(), 128 + 15);
    assert_eq!(
        Terminal::open(&["perch-no-such-command"], &[]).exit_code(),
        127
    );
}

#[test]
fn 終わる直前の大量の出力も欠けない() {
    let terminal = Terminal::sh("seq 1 60000; echo おわり");
    assert_eq!(terminal.exit_code(), 0);
    terminal.wait_for("おわり");
    assert_eq!(terminal.text().lines().count(), 60001);
}

#[test]
fn 日本語の入力が届く() {
    let terminal = Terminal::sh("echo ready; read -r line; echo \"[$line]\"");
    terminal.wait_for("ready");
    terminal.type_in("こんにちは、世界\r");
    terminal.wait_for("[こんにちは、世界]");
}

#[test]
fn 大量に貼り付けても欠けない() {
    let terminal = Terminal::sh("stty raw -echo; echo ready; head -c 300000 | cksum; stty sane");
    terminal.wait_for("ready");
    let pasted: String = (0..50_000).map(|line| format!("{line:05}\n")).collect();
    let mut rest = pasted.as_bytes();
    while !rest.is_empty() {
        let count = pty::write(
            terminal.child.master.as_raw_fd(),
            &rest[..rest.len().min(4096)],
        )
        .unwrap();
        rest = &rest[count..];
    }
    let expected = Command::new("sh")
        .args(["-c", "seq -f %05.0f 0 49999 | cksum"])
        .output()
        .unwrap();
    terminal.wait_for(String::from_utf8(expected.stdout).unwrap().trim());
}

#[test]
fn ctrl_c_は中の_cli_に届く() {
    let terminal =
        Terminal::sh("trap 'echo 中断; exit 130' INT; echo ready; while :; do sleep 0.1; done");
    terminal.wait_for("ready");
    terminal.type_in("\x03");
    terminal.wait_for("中断");
    assert_eq!(terminal.exit_code(), 130);
}

#[test]
fn 画面の大きさの変更が届く() {
    let terminal = Terminal::sh(
        "trap 'stty size; printf %0100d 7' WINCH; stty size; while :; do sleep 0.1; done",
    );
    terminal.wait_for("24 80");
    pty::resize(
        terminal.child.master.as_raw_fd(),
        Size {
            rows: 50,
            cols: 132,
        },
    )
    .unwrap();
    terminal.wait_for("50 132");
    let long = format!("{:0100}", 7);
    terminal.wait_for(&long);
    let Reply::Screen { rows, .. } = connect(&terminal).ask(&Request::Screen) else {
        panic!("画面を読めない");
    };
    assert!(
        rows.contains(&long),
        "写しが古い幅で折り返している: {rows:?}"
    );
}

#[test]
fn 端末が閉じたら_cli_も終わる() {
    let terminal = Terminal::sh("trap 'exit 9' HUP; echo ready; while :; do sleep 0.1; done");
    terminal.wait_for("ready");
    pty::signal(&terminal.child, libc::SIGHUP);
    assert_eq!(terminal.exit_code(), 9);
}

#[test]
fn cli_が止まるとシェルへ戻り_再開できる() {
    let terminal = Terminal::sh("echo ready; sleep 0.5; echo 再開");
    terminal.wait_for("ready");
    terminal.type_in("\x1a");
    assert!(matches!(terminal.change(), Change::Stopped));
    pty::signal(&terminal.child, libc::SIGCONT);
    terminal.wait_for("再開");
    assert_eq!(terminal.exit_code(), 0);
}

#[test]
fn 戻るシェルがない時は_ctrl_z_で固まらない() {
    let terminal = Terminal::without_shell("echo ready; sleep 0.5; echo 続行");
    terminal.wait_for("ready");
    terminal.type_in("\x1a");
    terminal.wait_for("続行");
}

#[test]
fn 終わったら端末の設定を戻しソケットを消す() {
    let perch = env!("CARGO_BIN_EXE_perch");
    let script = format!(
        "echo \"前=$(stty -g)\"; PERCH_OFF= {perch} wrap sh -c 'echo $PERCH_SOCKET; stty raw -echo'; echo \"後=$(stty -g)\""
    );
    let shell = Terminal::open(&["sh", "-c", &script], &[("PERCH_OFF", "1")]);
    assert_eq!(shell.exit_code(), 0);
    shell.wait_for("後=");
    let seen = shell.text();
    let after = |mark: &str| {
        let rest = seen.split(mark).nth(1).unwrap();
        let settings = rest.lines().next().unwrap();
        // macOS は生の入力から戻すと、未読を読み直す印 PENDIN を自分で立てる。
        settings.replace("lflag=200005cb", "lflag=5cb")
    };
    assert_eq!(after("前="), after("後="));
    assert!(seen.contains(".hook"), "{seen}");
    assert_eq!(fs::read_dir(&shell.dir).unwrap().count(), 0);
}

#[test]
fn 準備に失敗しても本物の_cli_が動く() {
    let script = "echo \"動いた[$PERCH_SOCKET]\"";
    for env in [
        ("PERCH_RUNTIME_DIR", "/dev/null/perch"),
        ("PERCH_RUNTIME_DIR", "/tmp"),
        ("PERCH_OFF", "1"),
    ] {
        let terminal = Terminal::open(&["sh", "-c", script], &[env]);
        terminal.wait_for("動いた[]");
        assert_eq!(terminal.exit_code(), 0);
    }
}

#[test]
fn 返答は貼り付けと_enter_で届き_利用者の送信とは区別される() {
    let script = "stty raw -echo; printf '\\033[?2004h準備完了'; dd bs=1 count=32 2>/dev/null | od -An -c | tr -d ' \\n'; printf '受信'; sleep 5";
    let terminal = Terminal::sh(script);
    terminal.wait_for("準備完了");
    let mut control = connect(&terminal);
    let mut watcher = connect(&terminal);
    watcher.send(&Request::Attach);
    assert!(matches!(watcher.receive(), AgentMessage::Snapshot { .. }));

    assert_eq!(control.ask(&text("はい\nok")), Reply::Written);
    terminal.type_in("abcdefghi\r");
    terminal.wait_for("受信");
    let seen = terminal.text();
    assert!(seen.contains("033[200~"), "{seen}");
    assert!(seen.contains("\\nok033[201~\\rabc"), "{seen}");

    assert!(matches!(watcher.receive(), AgentMessage::Submitted { .. }));
    watcher
        .stream
        .set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    assert!(
        watcher.replies.read_line(&mut String::new()).is_err(),
        "注入まで利用者の送信と数えた"
    );
}

#[test]
fn 端末に書きかけがあれば返答を書き込まない() {
    let terminal = Terminal::sh("stty raw -echo; printf '\\033[?2004h準備完了'; cat");
    terminal.wait_for("準備完了");
    let mut control = connect(&terminal);
    terminal.type_in("書きかけ");
    terminal.wait_for("書きかけ");
    let refused = Reply::Refused {
        reason: Refusal::DraftInTerminal,
    };
    assert_eq!(control.ask(&text("返答")), refused);
    assert!(!terminal.text().contains("返答"));
}

#[test]
fn 複数行を受け取れない_cli_には書き込まない() {
    let terminal = Terminal::sh("echo 準備完了; cat");
    terminal.wait_for("準備完了");
    let refused = Reply::Refused {
        reason: Refusal::CannotPaste,
    };
    assert_eq!(connect(&terminal).ask(&text("1\n2")), refused);
}

#[test]
fn 今の画面を読める() {
    let terminal =
        Terminal::sh("echo 古い; printf '\\033[2J\\033[H質問: どれ？\\r\\n1. 赤'; sleep 5");
    terminal.wait_for("1. 赤");
    let rows = vec!["質問: どれ？".to_owned(), "1. 赤".to_owned()];
    assert_eq!(
        connect(&terminal).ask(&Request::Screen),
        Reply::Screen { rows, lossy: false }
    );
}

#[test]
fn 対話しない使い方は包まない() {
    let dir = std::env::temp_dir().join(format!("perch-{}-headless", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let show = "echo \"動いた[$PERCH_SOCKET][$PERCH_SESSION_ID]\"";
    fs::write(dir.join("claude"), format!("#!/bin/sh\n{show}\n")).unwrap();
    let perch = env!("CARGO_BIN_EXE_perch");
    let claude = dir.join("claude").display().to_string();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    // 包まれた claude の中から呼ばれ、親のセッションの値を受け継いでいる場面。
    let inherited = "export PERCH_OFF= PERCH_SOCKET=親 PERCH_SESSION_ID=親;";
    for run in [
        format!("{perch} wrap {claude} -p 質問"),
        format!("{perch} wrap {claude} | cat"),
        format!("PERCH_OFF=1 {perch} wrap {claude}"),
    ] {
        let script = format!("{inherited} {run}");
        let terminal = Terminal::open(&["sh", "-c", &script], &[("PERCH_OFF", "1")]);
        terminal.wait_for("動いた");
        assert!(
            terminal.text().contains("動いた[][]"),
            "{run}: {}",
            terminal.text()
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn 標準エラーのリダイレクトはそのまま効く() {
    let perch = env!("CARGO_BIN_EXE_perch");
    let script = format!(
        "PERCH_OFF= {perch} wrap sh -c 'echo 表; echo 裏 >&2' 2>\"$PERCH_RUNTIME_DIR.err\""
    );
    let terminal = Terminal::open(&["sh", "-c", &script], &[("PERCH_OFF", "1")]);
    assert_eq!(terminal.exit_code(), 0);
    terminal.wait_for("表");
    assert!(!terminal.text().contains("裏"), "{}", terminal.text());
    let log = std::path::PathBuf::from(format!("{}.err", terminal.dir.display()));
    assert_eq!(fs::read_to_string(&log).unwrap(), "裏\n");
    fs::remove_file(log).unwrap();
}

#[test]
fn 開けるファイルの数が足りなくても_cli_は動く() {
    let perch = env!("CARGO_BIN_EXE_perch");
    let script = format!(
        "for n in $(seq 7 24); do (ulimit -n $n; PERCH_OFF= {perch} wrap echo \"[$n]\"); done; echo 終わり"
    );
    let terminal = Terminal::open(&["sh", "-c", &script], &[("PERCH_OFF", "1")]);
    terminal.wait_for("終わり");
    for n in 7..=24 {
        assert!(
            terminal.text().contains(&format!("[{n}]")),
            "{n}: {}",
            terminal.text()
        );
    }
}

#[test]
fn スクリプトから起動しても_ctrl_z_でシェルへ戻り_fg_で再開できる() {
    let perch = env!("CARGO_BIN_EXE_perch");
    let shell = Terminal::open(
        &["bash", "--norc", "--noprofile", "-i"],
        &[("PERCH_OFF", "1"), ("PS1", "$ ")],
    );
    shell.type_in(&format!(
        "sh -c \"PERCH_OFF= {perch} wrap sh -c 'echo rea''dy; sleep 0.5; echo re''sumed'; echo af''ter\"\r"
    ));
    shell.wait_for("ready");
    shell.type_in("\x1a");
    shell.wait_for("Stopped");
    shell.type_in("fg\r");
    shell.wait_for("resumed");
    shell.wait_for("after");
}

#[test]
fn キーは_cli_の状態に合う並びで届く() {
    let script = "stty raw -echo; printf '通常'; dd bs=1 count=4 2>/dev/null | od -An -c | tr -d ' \\n'; \
                  printf '\\033[?1h応用'; dd bs=1 count=4 2>/dev/null | od -An -c | tr -d ' \\n'; printf '受信'; sleep 5";
    let terminal = Terminal::sh(script);
    terminal.wait_for("通常");
    let mut control = connect(&terminal);
    let mut press = |key| assert_eq!(control.ask(&Request::Key { key }), Reply::Written);
    press(TerminalKey::Up);
    press(TerminalKey::Enter);
    terminal.wait_for("応用");
    press(TerminalKey::Down);
    press(TerminalKey::Escape);
    terminal.wait_for("受信");
    let seen = terminal.text();
    assert!(seen.contains("033[A\\r"), "{seen}");
    assert!(seen.contains("033OB033"), "{seen}");
}

#[test]
fn 断った返答を後から書き込まない() {
    let terminal = Terminal::sh("stty raw -echo; printf '準備完了'; cat");
    terminal.wait_for("準備完了");
    let mut control = connect(&terminal);
    terminal.type_in("\x1b[200~貼り付け中");
    terminal.wait_for("貼り付け中");
    let refused = Reply::Refused {
        reason: Refusal::Unavailable,
    };
    assert_eq!(
        control.ask(&Request::Key {
            key: TerminalKey::Enter
        }),
        refused
    );
    terminal.type_in("\x1b[201~おわり");
    terminal.wait_for("おわり");
    thread::sleep(Duration::from_millis(200));
    assert!(!terminal.text().contains('\r'), "{:?}", terminal.text());
}

#[test]
fn cli_が読まない間に期限が過ぎたら_enter_を送らず結果不明とする() {
    let script = "stty raw -echo; printf '\\033[?2004h準備完了'; sleep 5; printf '再開'; cat";
    let terminal = Terminal::sh(script);
    terminal.wait_for("準備完了");
    let long = "a".repeat(200_000);
    assert_eq!(connect(&terminal).ask(&text(&long)), Reply::Unconfirmed);
    terminal.wait_for("\x1b[201~");
    thread::sleep(Duration::from_millis(400));
    assert!(!terminal.text().contains('\r'));
}
