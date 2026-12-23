//! 画面の形が分からない CLI でも、呼ばれたことと完了に気づけるかを確かめる。

mod common;

use std::{
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
};

use common::{Screen, Terminal};
use perch_proto::{AgentMessage, Answer, Body, DeliveryOutcome, Item, ItemDetail, TerminalKey};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("perch-agy-{}-{name}", std::process::id()));
        std::fs::create_dir_all(home.join(".local/share/perch")).unwrap();
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake-agy.py");
        let _ = symlink(fake, home.join("agy"));
        let perch = home.join(".local/share/perch/perch");
        let _ = symlink(env!("CARGO_BIN_EXE_perch"), perch);
        Self(home)
    }

    fn hooks(&self, action: &str) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_perch"))
            .args(["hooks", action, "antigravity"])
            .env("HOME", &self.0)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn start(&self) -> (Terminal, Screen) {
        let terminal = Terminal::open(
            &[self.0.join("agy").to_str().unwrap()],
            &[("HOME", self.0.to_str().unwrap())],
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
fn 登録すると質問と完了が届き_矢印や決定のキーで答えられる() {
    let home = Home::new("hooks");
    let file = home.0.join(".gemini/config/hooks.json");
    assert!(home.hooks("show").contains("hook antigravity"));
    assert!(!file.exists(), "見せるだけで書いてはいけない");
    home.hooks("add");

    let (terminal, mut screen) = home.start();
    terminal.type_in("ask\r");
    let item = screen.item();
    assert_eq!(item.detail, ItemDetail::Waiting);
    assert_eq!(item.summary, "どちらにしますか？");
    assert!(shown(&item).contains("* 乙"));
    screen.send(
        &item,
        Answer::Key {
            key: TerminalKey::Enter,
        },
    );
    let done = screen.wait(|message| match message {
        AgentMessage::ItemChanged { item }
            if item.detail == ItemDetail::Done && item.body.is_some() =>
        {
            Some(item)
        }
        _ => None,
    });
    assert!(shown(&done).contains("終わりました: ask"));

    home.hooks("remove");
    assert!(!file.exists());
}

#[test]
fn 登録していなくても_音で呼ばれたら入力待ちとして知らせる() {
    let home = Home::new("bell");
    let (terminal, mut screen) = home.start();
    terminal.type_in("permit\r");
    let item = screen.item();
    assert_eq!(item.detail, ItemDetail::Waiting);
    assert!(shown(&item).contains("Allow this command?"));
    screen.send(
        &item,
        Answer::Text {
            text: "はい".into(),
        },
    );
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
fn 完了の音は_入力待ちと二重に知らせない() {
    let home = Home::new("once");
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
