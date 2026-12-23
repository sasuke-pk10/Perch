//! Codex の代役を使い、画面だけで分かる質問と、Hook で補う中身を確かめる。

mod common;

use std::{path::Path, thread, time::Duration};

use common::{Screen, Terminal, press};
use perch_proto::{AgentMessage, Answer, DeliveryOutcome, Item, ItemDetail, Selection};

fn codex(name: &str, env: &[(&str, &str)]) -> (Terminal, Screen) {
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake-codex.py");
    let names = std::env::temp_dir().join(format!("perch-codex-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&names).unwrap();
    let path = names.join("codex");
    let _ = std::os::unix::fs::symlink(fake, &path);
    let terminal = Terminal::open(&[path.to_str().unwrap()], env);
    terminal.wait_for("はじめまして");
    let screen = Screen::open(&terminal.dir);
    assert_eq!(screen.snapshot(), (1, vec![]));
    (terminal, screen)
}

const TRUSTED: &[(&str, &str)] = &[("FAKE_TRUST", "1")];

fn decide(approve: bool, feedback: Option<&str>) -> Answer {
    Answer::Decision {
        approve,
        feedback: feedback.map(str::to_owned),
    }
}

fn delivered(screen: &Screen) {
    let outcome = screen.wait(|message| match message {
        AgentMessage::Delivery { outcome, .. } => Some(outcome),
        _ => None,
    });
    assert_eq!(outcome, DeliveryOutcome::Delivered);
}

fn command(item: &Item) -> &str {
    match &item.detail {
        ItemDetail::Approval { command, .. } => command,
        other => panic!("{other:?}"),
    }
}

#[test]
fn hook_を認めていなくても_承認に気づいて答えられる() {
    let (terminal, mut screen) = codex("untrusted", &[]);
    terminal.type_in("bash\r");
    let item = screen.item();
    assert_eq!(item.summary, "ファイルを作るため");
    screen.send(&item, decide(true, None));
    delivered(&screen);
    terminal.wait_for("今回だけ許可");
}

#[test]
fn hook_があれば_画面で省かれたコマンドも全文が分かる() {
    let (terminal, mut screen) = codex("full", TRUSTED);
    terminal.type_in("bash\r");
    let item = screen.item();
    assert!(command(&item).ends_with("/tmp/perch-example"));
    assert!(command(&item).len() > 80);
    screen.send(&item, decide(true, None));
    let done = screen.wait(|message| match message {
        AgentMessage::ItemChanged { item } if item.detail == ItemDetail::Done => Some(item),
        _ => None,
    });
    assert_eq!(done.summary, "今回だけ許可");
}

#[test]
fn 拒否の理由は_次の指示として届く() {
    let (terminal, mut screen) = codex("deny", TRUSTED);
    terminal.type_in("bash\r");
    let item = screen.item();
    screen.send(&item, decide(false, Some("別の場所にして")));
    delivered(&screen);
    terminal.wait_for("受け取り: 別の場所にして");
}

#[test]
fn 自動で審査される承認は_質問として知らせない() {
    let (terminal, screen) = codex("auto", TRUSTED);
    terminal.type_in("auto\r");
    let item = screen.item();
    assert_eq!(item.detail, ItemDetail::Done);
}

#[test]
fn 質問に選択肢でも自由記述でも答えられる() {
    for (name, selection, result) in [
        ("choice", (vec![1], None), "回答: 案B"),
        (
            "notes",
            (vec![], Some("両方の中間")),
            "回答: None of the above（両方の中間）",
        ),
        ("both", (vec![1], Some("急がない")), "回答: 案B（急がない）"),
    ] {
        let (terminal, mut screen) = codex(name, &[]);
        terminal.type_in("ask\r");
        let item = screen.item();
        assert_eq!(item.summary, "どれにしますか？");
        let selection = Selection {
            option_indexes: selection.0,
            text: selection.1.map(str::to_owned),
        };
        screen.send(
            &item,
            Answer::Selections {
                selections: vec![selection],
            },
        );
        delivered(&screen);
        terminal.wait_for(result);
    }
}

#[test]
fn 端末で答えた承認は片付き_同じ画面を二度知らせない() {
    let (terminal, screen) = codex("terminal", &[]);
    terminal.type_in("bash\r");
    let item = screen.item();
    thread::sleep(Duration::from_secs(1));
    terminal.type_in("1");
    let next = screen.wait(|message| match message {
        AgentMessage::ItemChanged { item } => Some(item),
        _ => None,
    });
    assert_eq!((next.id, next.resolved_in_terminal), (item.id, Some(true)));
}

#[test]
fn 確かめていない古い版には_hook_を渡さない() {
    let (terminal, screen) = codex("old", &[("FAKE_TRUST", "1"), ("FAKE_VERSION", "0.99.0")]);
    terminal.type_in("bash\r");
    // Hook が動けば全文になるので、画面で省かれたままなら渡していない。
    assert!(command(&screen.item()).len() < 80);
}

#[test]
fn 承認画面の文言が変わっても_待っていることは知らせる() {
    let (terminal, mut screen) = codex("odd", TRUSTED);
    terminal.type_in("odd\r");
    let item = screen.item();
    assert_eq!(item.detail, ItemDetail::Waiting);
    screen.send(&item, press(&item, perch_proto::TerminalKey::Enter));
    delivered(&screen);
    terminal.wait_for("進んだ");
}

#[test]
fn 待たずに出された質問は_完了でなく質問として届き_答えが次の指示になる() {
    let (terminal, mut screen) = codex("left", &[("FAKE_TRUST", "1")]);
    terminal.type_in("left\r");
    let item = screen.item();
    let ItemDetail::Question { questions } = &item.detail else {
        panic!("{item:?}");
    };
    assert_eq!(questions[1].options[1].label, "小");
    // 画面に選択肢が出ない質問なので、しばらく経っても片付けない。
    std::thread::sleep(std::time::Duration::from_secs(2));
    let choose = |index| Selection {
        option_indexes: vec![index],
        text: None,
    };
    let selections = vec![choose(1), choose(0)];
    assert_eq!(
        screen.reply(&item, Answer::Selections { selections }),
        DeliveryOutcome::Delivered
    );
    terminal.wait_for("大きさは？ → 大");
}
