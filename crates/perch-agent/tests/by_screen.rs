//! 画面の形が分からない CLI でも、呼ばれたことと完了に気づけるかを確かめる。

mod common;

use std::{
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
};

use common::{Screen, Terminal, press};
use perch_proto::{
    AgentMessage, Answer, Body, DeliveryOutcome, Item, ItemDetail, Selection, TerminalKey,
};

struct Home {
    dir: PathBuf,
    cli: &'static str,
}

impl Home {
    /// `cli` は、登録する時の名前。
    fn new(cli: &'static str, name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("perch-{cli}-{}-{name}", std::process::id()));
        let (fake, command) = match cli {
            "kiro" => ("tests/fake-kiro.py", "kiro-cli"),
            _ => ("tests/fake-agy.py", "agy"),
        };
        std::fs::create_dir_all(home.join(".local/share/perch")).unwrap();
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join(fake);
        let _ = symlink(fake, home.join(command));
        let perch = home.join(".local/share/perch/perch");
        let _ = symlink(env!("CARGO_BIN_EXE_perch"), perch);
        Self { dir: home, cli }
    }

    fn hooks(&self, action: &str) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_perch"))
            .args(["hooks", action, self.cli])
            .env("HOME", &self.dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn start(&self) -> (Terminal, Screen) {
        let command = if self.cli == "kiro" {
            "kiro-cli"
        } else {
            "agy"
        };
        let terminal = Terminal::open(
            &[self.dir.join(command).to_str().unwrap()],
            &[("HOME", self.dir.to_str().unwrap())],
        );
        terminal.wait_for("はじめまして");
        let screen = Screen::open(&terminal.dir);
        screen.snapshot();
        (terminal, screen)
    }
}

fn shown(item: &Item) -> String {
    match &item.body {
        Some(Body::Screen { rows }) => rows.join("\n"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn 登録すると質問が選択肢つきで届き_選ぶか書くかして答えられる() {
    let home = Home::new("antigravity", "hooks");
    let file = home.dir.join(".gemini/config/hooks.json");
    assert!(home.hooks("show").contains("hook antigravity"));
    assert!(!file.exists(), "見せるだけで書いてはいけない");
    home.hooks("add");

    let (terminal, mut screen) = home.start();
    let choose = |indexes: &[u32], text: Option<&str>| Selection {
        option_indexes: indexes.to_vec(),
        text: text.map(str::to_owned),
    };
    for (prompt, selections, answer) in [
        ("ask", vec![choose(&[1], None)], "A1: 乙"),
        ("ask", vec![choose(&[], Some("丙"))], "A1: 丙"),
        (
            "asks",
            vec![
                choose(&[1, 2], None),
                choose(&[1], None),
                choose(&[0], None),
            ],
            "A1: 芋, 米 / A2: いいえ / A3: はい",
        ),
        (
            "asks",
            vec![
                choose(&[0], Some("むぎ")),
                choose(&[0], None),
                choose(&[], Some("明日まで")),
            ],
            "A1: 豆, むぎ / A2: はい / A3: 明日まで",
        ),
    ] {
        terminal.type_in(&format!("{prompt}\r"));
        let item = screen.wait(|message| match message {
            AgentMessage::ItemChanged { item }
                if matches!(item.detail, ItemDetail::Question { .. })
                    && item.resolved_in_terminal.is_none() =>
            {
                Some(item)
            }
            _ => None,
        });
        assert_eq!(
            screen.reply(&item, Answer::Selections { selections }),
            DeliveryOutcome::Delivered
        );
        terminal.wait_for(&format!("終わりました: {answer}"));
    }

    home.hooks("remove");
    assert!(!file.exists());
}

#[test]
fn コマンドの承認は_登録しなくても今回だけ許可でき_断って理由を伝えられる() {
    let home = Home::new("antigravity", "command");
    let (terminal, mut screen) = home.start();
    let next = |screen: &Screen| {
        screen.wait(|message| match message {
            AgentMessage::ItemChanged { item }
                if matches!(item.detail, ItemDetail::Approval { .. })
                    && item.resolved_in_terminal.is_none() =>
            {
                Some(item)
            }
            _ => None,
        })
    };
    terminal.type_in("command\r");
    let item = next(&screen);
    let ItemDetail::Approval { command, .. } = &item.detail else {
        panic!("{item:?}");
    };
    assert_eq!(
        command,
        "npm run deploy -- --target production --region ap-northeast-1"
    );
    let decide = |approve, feedback: Option<&str>| Answer::Decision {
        approve,
        feedback: feedback.map(str::to_owned),
    };
    assert_eq!(
        screen.reply(&item, decide(true, None)),
        DeliveryOutcome::Delivered
    );
    terminal.wait_for("終わりました: 今回だけ許可");

    terminal.type_in("command\r");
    let item = next(&screen);
    screen.send(&item, decide(false, Some("先に試して")));
    terminal.wait_for("終わりました: 先に試して");

    // 端末で断ると Hook は何も届かないので、画面から消えたことで片付ける。
    terminal.type_in("command\r");
    let item = next(&screen);
    terminal.type_in("\x1b");
    screen.wait(|message| match message {
        AgentMessage::ItemChanged { item: now }
            if now.id == item.id && now.resolved_in_terminal == Some(true) =>
        {
            Some(())
        }
        _ => None,
    });
}

#[test]
fn 登録していなくても_音で呼ばれたら入力待ちとして知らせる() {
    let home = Home::new("antigravity", "bell");
    let (terminal, mut screen) = home.start();
    terminal.type_in("permit\r");
    let item = screen.item();
    assert_eq!(item.detail, ItemDetail::Waiting);
    assert!(shown(&item).contains("Allow this command?"));
    screen.send(&item, Answer::Text { text: "Yes".into() });
    let outcome = screen.wait(|message| match message {
        AgentMessage::Delivery { outcome, .. } => Some(outcome),
        _ => None,
    });
    // 返した言葉は、もともと画面の質問文にもある。
    // 文字が入らない画面で Enter だけを送ると、選ばれている「Yes」を認めてしまう。
    assert_eq!(outcome, DeliveryOutcome::Unconfirmed);
    std::thread::sleep(std::time::Duration::from_secs(1));
    assert!(!terminal.text().contains("終わりました"));
}

#[test]
fn 番号だけが違う許可も_別のものとして知らせる() {
    let home = Home::new("antigravity", "numbers");
    let (terminal, mut screen) = home.start();
    terminal.type_in("numbers\r");
    let first = screen.item();
    assert_eq!(
        screen.reply(&first, press(&first, TerminalKey::Enter)),
        DeliveryOutcome::Delivered
    );
    let second = screen.wait(|message| match message {
        AgentMessage::ItemChanged { item } if item.id != first.id => Some(item),
        _ => None,
    });
    assert!(shown(&second).contains("build-2"));
}

#[test]
fn 続けて許可を求められても_見ていないものを認めない() {
    let home = Home::new("antigravity", "twice");
    let (terminal, mut screen) = home.start();
    let enter = |item| press(item, TerminalKey::Enter);
    terminal.type_in("twice\r");
    let first = screen.item();
    assert!(shown(&first).contains("ls"));
    assert_eq!(
        screen.reply(&first, enter(&first)),
        DeliveryOutcome::Delivered
    );
    let second = screen.wait(|message| match message {
        AgentMessage::ItemChanged { item } if item.id != first.id => Some(item),
        _ => None,
    });
    assert!(shown(&second).contains("rm -rf"));
    assert_eq!(
        screen.reply(&first, enter(&first)),
        DeliveryOutcome::NotWritten
    );
    assert!(!terminal.text().contains("終わりました"));
    // 1つ目の画面を見て選んだものは、2つ目には使わない。
    assert_eq!(
        screen.reply(&second, enter(&first)),
        DeliveryOutcome::NotWritten
    );
    screen.send(&second, press(&second, TerminalKey::Down));
    let moved = screen.item();
    assert_eq!(moved.id, second.id);
    assert!(shown(&moved).contains("* No"), "選んだ位置が写しに出ない");
}

#[test]
fn 完了の音は_入力待ちと二重に知らせない() {
    let home = Home::new("antigravity", "once");
    home.hooks("add");
    let (terminal, screen) = home.start();
    terminal.type_in("title\r");
    let item = screen.item();
    assert_eq!(item.detail, ItemDetail::Done);
    std::thread::sleep(std::time::Duration::from_secs(2));
    while let Ok(message) = screen.messages.try_recv() {
        if let AgentMessage::ItemChanged { item } = message {
            assert_eq!(item.detail, ItemDetail::Done);
        }
    }
}

fn next_open(screen: &Screen) -> Item {
    screen.wait(|message| match message {
        AgentMessage::ItemChanged { item }
            if item.resolved_in_terminal.is_none() && item.detail != ItemDetail::Done =>
        {
            Some(item)
        }
        _ => None,
    })
}

#[test]
fn kiro_の承認と質問に_番号キーを使わずに答えられる() {
    for registered in [true, false] {
        let home = Home::new("kiro", if registered { "hooks" } else { "bare" });
        if registered {
            home.hooks("add");
        }
        let (terminal, mut screen) = home.start();
        let decide = |approve, feedback: Option<&str>| Answer::Decision {
            approve,
            feedback: feedback.map(str::to_owned),
        };
        terminal.type_in("permit\r");
        let item = next_open(&screen);
        let ItemDetail::Approval { command, .. } = &item.detail else {
            panic!("{item:?}");
        };
        assert_eq!(
            command,
            "npm run deploy -- --target production --region ap-northeast-1"
        );
        assert_eq!(
            screen.reply(&item, decide(true, None)),
            DeliveryOutcome::Delivered
        );
        terminal.wait_for("終わりました: 今回だけ許可");

        terminal.type_in("write\r");
        let item = next_open(&screen);
        let body = format!("{:?}", item.body);
        assert!(
            body.contains(if registered {
                "二行目"
            } else {
                "added 2 lines"
            }),
            "{body}"
        );
        assert_eq!(
            screen.reply(&item, decide(false, None)),
            DeliveryOutcome::Delivered
        );
        terminal.wait_for("終わりました: 拒否");

        for (indexes, text, answer) in [
            (vec![1], None, "緑"),
            (vec![], Some("むらさき"), "むらさき"),
            (vec![], Some("1. むらさき"), "1. むらさき"),
        ] {
            terminal.type_in("ask\r");
            let item = next_open(&screen);
            let ItemDetail::Question { questions } = &item.detail else {
                panic!("{item:?}");
            };
            assert_eq!(questions[0].options[0].label, "青");
            assert_eq!(
                questions[0].options[1].description.as_deref(),
                Some("森の色")
            );
            let selections = vec![Selection {
                option_indexes: indexes,
                text: text.map(str::to_owned),
            }];
            assert_eq!(
                screen.reply(&item, Answer::Selections { selections }),
                DeliveryOutcome::Delivered
            );
            terminal.wait_for(&format!("終わりました: {answer}"));
        }

        terminal.type_in("permit\r");
        let item = next_open(&screen);
        screen.send(&item, decide(false, Some("先に試して")));
        terminal.wait_for("終わりました: 先に試して");
        if registered {
            let done = screen.item();
            assert_eq!(done.detail, ItemDetail::Done);
            let text = "1. これ\n2. あれ".to_owned();
            assert_eq!(
                screen.reply(&done, Answer::Text { text }),
                DeliveryOutcome::Delivered
            );
        }
        home.hooks("remove");
        assert!(!home.dir.join(".kiro/hooks/perch.json").exists());
    }
}

#[test]
fn kiro_が自動で認めたものは知らせず_完了だけを知らせる() {
    let home = Home::new("kiro", "trusted");
    home.hooks("add");
    let (terminal, screen) = home.start();
    terminal.type_in("trusted\r");
    assert_eq!(screen.item().detail, ItemDetail::Done);
}

#[test]
fn kiro_を理由つきで拒否した直後に次の承認が出ても_勝手に許可しない() {
    for scene in ["queue", "gap"] {
        let home = Home::new("kiro", scene);
        let (terminal, mut screen) = home.start();
        terminal.type_in(&format!("{scene}\r"));
        let first = next_open(&screen);
        let refuse = |feedback: Option<&str>| Answer::Decision {
            approve: false,
            feedback: feedback.map(str::to_owned),
        };
        screen.send(&first, refuse(Some("やめて")));
        let second = next_open(&screen);
        let outcome = screen.wait(|message| match message {
            AgentMessage::Delivery { outcome, .. } => Some(outcome),
            _ => None,
        });
        assert_eq!(outcome, DeliveryOutcome::Unconfirmed);
        let ItemDetail::Approval { command, .. } = &second.detail else {
            panic!("{second:?}");
        };
        assert_eq!(command, "rm -rf /work");
        assert_eq!(
            screen.reply(&second, refuse(None)),
            DeliveryOutcome::Delivered
        );
        terminal.wait_for("終わりました: 2件目は拒否");
    }
}

#[test]
fn kiro_の同じファイルへの次の編集を_前の差分を見せたまま許可しない() {
    let home = Home::new("kiro", "edits");
    let (terminal, mut screen) = home.start();
    let yes = || Answer::Decision {
        approve: true,
        feedback: None,
    };
    terminal.type_in("edits\r");
    let old = next_open(&screen);
    assert!(format!("{:?}", old.body).contains("古い差分"));
    terminal.type_in("\r");
    let new = next_open(&screen);
    assert!(format!("{:?}", new.body).contains("新しい差分"));
    assert_ne!(screen.reply(&old, yes()), DeliveryOutcome::Delivered);
    assert_eq!(screen.reply(&new, yes()), DeliveryOutcome::Delivered);
    terminal.wait_for("終わりました: 今回だけ許可と今回だけ許可");
}

/// 最初の知らせから「完了」までに届いた、項目の要約と答えられるか。
fn told_until_done(screen: &Screen, terminal: &Terminal, approve: &str) -> Vec<(String, bool)> {
    let mut told = Vec::new();
    loop {
        let item = screen.wait(|message| match message {
            AgentMessage::ItemChanged { item } if item.resolved_in_terminal.is_none() => Some(item),
            _ => None,
        });
        // 完了には、後から画面の写しが付く。
        if item.detail == ItemDetail::Done {
            return told;
        }
        told.push((item.summary, item.replyable));
        terminal.type_in(approve);
    }
}

#[test]
fn 手伝いの完了は知らせず_承認とメインの完了だけを知らせる() {
    for (cli, scene, approve, asked) in [
        ("kiro", "helper", "\r", "計算する"),
        ("antigravity", "helper", "\x0b", "rm -rf ./nothing-here"),
        ("antigravity", "slow", "\x0b", "rm -rf ./nothing-here"),
    ] {
        let home = Home::new(cli, scene);
        home.hooks("add");
        let (terminal, screen) = home.start();
        terminal.type_in(&format!("{scene}\r"));
        assert_eq!(
            told_until_done(&screen, &terminal, approve),
            [(format!("サブエージェント：{asked}"), false)],
            "{cli} {scene}"
        );
    }
}

#[test]
fn antigravity_の裏にコマンドが残っていても_メインの完了を知らせる() {
    let home = Home::new("antigravity", "server");
    home.hooks("add");
    let (terminal, screen) = home.start();
    terminal.type_in("server\r");
    assert_eq!(screen.item().detail, ItemDetail::Done);
}

#[test]
fn antigravity_がタイマーを待つ間は_完了を知らせない() {
    let home = Home::new("antigravity", "timer");
    home.hooks("add");
    let (terminal, mut screen) = home.start();
    terminal.type_in("timer\r");
    let item = screen.item();
    assert_eq!(item.summary, "次は？");
    let selections = vec![Selection {
        option_indexes: vec![0],
        text: None,
    }];
    screen.reply(&item, Answer::Selections { selections });
    terminal.wait_for("終わりました: A1: 続ける");
    screen.wait(|message| match message {
        AgentMessage::ItemChanged { item } if item.detail == ItemDetail::Done => Some(()),
        _ => None,
    });
}

#[test]
fn antigravity_の手伝いが_再開しても裏にコマンドを残しても_完了は終わった時に1度だけ知らせる() {
    for (scene, last) in [
        ("again", "終わりました"),
        ("leave", "任せました"),
        ("nap", "終わりました"),
    ] {
        let home = Home::new("antigravity", scene);
        home.hooks("add");
        let (terminal, screen) = home.start();
        terminal.type_in(&format!("{scene}\r"));
        let rows = screen.wait(|message| match message {
            AgentMessage::ItemChanged { item } if item.detail == ItemDetail::Done => item.body,
            _ => None,
        });
        assert!(format!("{rows:?}").contains(last), "{scene}: {rows:?}");
    }
}
