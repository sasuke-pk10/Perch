//! 端末の `perch wrap`、Hook、`perch bridge` をつなぎ、
//! 画面側から見える項目と、返答が CLI へ届くまでを確かめる。

mod common;

use std::{path::Path, thread, time::Duration};

use common::{Screen, Terminal, press, until};
use perch_agent::pty;
use perch_proto::{
    AgentMessage, Answer, Body, DeliveryOutcome, ItemDetail, Selection, SessionActivity,
    TerminalKey,
};

/// 実物の代わりの Claude Code を `claude` という名前で動かす。
fn claude() -> (Terminal, Screen) {
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake-claude.py");
    let names = std::env::temp_dir().join(format!("perch-names-{}", std::process::id()));
    std::fs::create_dir_all(&names).unwrap();
    let name = names.join("claude");
    let _ = std::os::unix::fs::symlink(fake, &name);
    let terminal = Terminal::open(&[name.to_str().unwrap()], &[]);
    terminal.wait_for("はじめまして");
    // 最初の Hook が届くまでは、まだ現れない。
    let screen = until(|| {
        let screen = Screen::open(&terminal.dir);
        (screen.snapshot() == (1, vec![])).then_some(screen)
    })
    .expect("セッションが現れない");
    (terminal, screen)
}

fn choose(options: &[u32], text: Option<&str>) -> Selection {
    Selection {
        option_indexes: options.to_vec(),
        text: text.map(str::to_owned),
    }
}

fn selections(selections: Vec<Selection>) -> Answer {
    Answer::Selections { selections }
}

fn decide(approve: bool, feedback: Option<&str>) -> Answer {
    Answer::Decision {
        approve,
        feedback: feedback.map(str::to_owned),
    }
}

/// 場面を1つ起こして返答し、CLI が受け取った内容を確かめる。
fn round(scene: &str, answer: Answer, result: &str) {
    let (terminal, mut screen) = claude();
    terminal.type_in(&format!("{scene}\r"));
    let item = screen.item();
    screen.send(&item, answer);
    // 速い CLI では、到達の知らせより先に完了が届く。
    let (mut outcome, mut done) = (None, None);
    screen.wait(|message| {
        match message {
            AgentMessage::Delivery { outcome: found, .. } => outcome = Some(found),
            AgentMessage::ItemChanged { item } if item.detail == ItemDetail::Done => {
                done = Some(item);
            }
            _ => {}
        }
        (outcome.is_some() && done.is_some()).then_some(())
    });
    assert_eq!(outcome, Some(DeliveryOutcome::Delivered), "{scene}");
    assert_eq!(
        done.unwrap().body,
        Some(Body::Markdown {
            text: result.into()
        })
    );
}

#[test]
fn 選択肢で答えられる() {
    round("ask", selections(vec![choose(&[1], None)]), "回答: ぶどう");
}

#[test]
fn 自由記述の複数行で答えられる() {
    round(
        "ask",
        selections(vec![choose(&[], Some("みかん\n旬なので"))]),
        "回答: みかん\n旬なので",
    );
}

#[test]
fn 複数選択と自由記述を合わせて答えられる() {
    round(
        "multi",
        selections(vec![choose(&[0, 2], None)]),
        "回答: 開発, 本番",
    );
    round(
        "multi",
        selections(vec![choose(&[1], Some("社内だけ"))]),
        "回答: 検証, 社内だけ",
    );
}

#[test]
fn 二つの質問にまとめて答えられる() {
    round(
        "pair",
        selections(vec![choose(&[0], None), choose(&[1], None)]),
        "回答: 開発 / 一括",
    );
    round(
        "pair",
        selections(vec![
            choose(&[2], Some("補足")),
            choose(&[], Some("様子見")),
        ]),
        "回答: 本番, 補足 / 様子見",
    );
}

#[test]
fn 承認は今回だけの許可を選ぶ() {
    round("bash", decide(true, None), "今回だけ許可");
    round("plan", decide(true, None), "手動で確認しながら進める");
}

#[test]
fn 編集は_変わる中身を見てから許可できる() {
    let (terminal, mut screen) = claude();
    terminal.type_in("edit\r");
    let item = screen.item();
    let Some(Body::Markdown { text }) = &item.body else {
        panic!("{:?}", item.body)
    };
    assert!(text.contains("古い") && text.contains("新しい"));
    assert_eq!(
        screen.reply(&item, decide(true, None)),
        DeliveryOutcome::Delivered
    );
    terminal.wait_for("編集を許可");
}

#[test]
fn 書き出しが同じ別のコマンドを_取り違えて許可しない() {
    let (terminal, mut screen) = claude();
    terminal.type_in("twin\r");
    let shown = screen.item();
    let hidden = screen.item();
    terminal.wait_for("npm test");
    assert_eq!(
        screen.reply(&hidden, decide(true, None)),
        DeliveryOutcome::NotWritten
    );
    assert_eq!(
        screen.reply(&shown, decide(true, None)),
        DeliveryOutcome::Delivered
    );
    terminal.wait_for("rm -rf build");
    assert_eq!(
        screen.reply(&hidden, decide(true, None)),
        DeliveryOutcome::Delivered
    );
    terminal.wait_for("終わり");
}

#[test]
fn 端末で番号を押して答えた後も_続きを指示できる() {
    let (terminal, mut screen) = claude();
    terminal.type_in("bash\r");
    screen.item();
    thread::sleep(Duration::from_millis(600));
    terminal.type_in("1");
    let done = screen.wait(|message| match message {
        AgentMessage::ItemChanged { item } if item.detail == ItemDetail::Done => Some(item),
        _ => None,
    });
    terminal.wait_for("今回だけ許可");
    let text = Answer::Text {
        text: "続けて".into(),
    };
    assert_eq!(screen.reply(&done, text), DeliveryOutcome::Delivered);
}

#[test]
fn 計画は理由がなくても差し戻せる() {
    let (terminal, mut screen) = claude();
    terminal.type_in("plan\r");
    let item = screen.item();
    assert_eq!(
        screen.reply(&item, decide(false, None)),
        DeliveryOutcome::Delivered
    );
    terminal.wait_for("中断");
}

#[test]
fn 理由を添えて差し戻せる() {
    round(
        "bash",
        decide(false, Some("別の場所に\n作って")),
        "拒否: 別の場所に\n作って",
    );
    round(
        "plan",
        decide(false, Some("手順を減らして")),
        "差し戻し: 手順を減らして",
    );
}

#[test]
fn 理由のない拒否は中断になる() {
    let (terminal, mut screen) = claude();
    for scene in ["bash", "plan"] {
        terminal.type_in(&format!("{scene}\r"));
        let item = screen.item();
        assert_eq!(
            screen.reply(&item, decide(false, None)),
            DeliveryOutcome::Delivered
        );
        until(|| terminal.text().contains("⏺ 中断").then_some(())).unwrap();
    }
}

#[test]
fn 完了やエラーに続けて指示できる() {
    let (terminal, mut screen) = claude();
    terminal.type_in("こんにちは\r");
    let done = screen.item();
    assert_eq!(done.summary, "受け取り: こんにちは");
    let next = Answer::Text {
        text: "error".into(),
    };
    assert_eq!(screen.reply(&done, next), DeliveryOutcome::Delivered);
    let failed = screen.item();
    assert_eq!(failed.detail, ItemDetail::Error);
    assert_eq!(failed.summary, "API Error: Rate limit reached");
}

#[test]
fn 端末で答えた質問は回答済みになり_返答しても書き込まない() {
    let (terminal, mut screen) = claude();
    terminal.type_in("ask\r");
    let item = screen.item();
    terminal.type_in("1");
    let answered = screen.item();
    assert_eq!(
        (answered.id, answered.resolved_in_terminal),
        (item.id.clone(), Some(true))
    );
    assert_eq!(
        screen.reply(&item, selections(vec![choose(&[1], None)])),
        DeliveryOutcome::NotWritten
    );
}

#[test]
fn 端末で取りやめた質問も_hook_なしで片付く() {
    let (terminal, screen) = claude();
    terminal.type_in("ask\r");
    let item = screen.item();
    terminal.wait_for("好きな果物は？");
    thread::sleep(Duration::from_millis(600));
    terminal.type_in("\x1b");
    let answered = screen.item();
    assert_eq!(
        (answered.id, answered.resolved_in_terminal),
        (item.id, Some(true))
    );
}

#[test]
fn 画面が期待と違えば書き込まない() {
    let (terminal, mut screen) = claude();
    terminal.type_in("こんにちは\r");
    let done = screen.item();
    assert_eq!(
        screen.reply(&done, press(&done, TerminalKey::Enter)),
        DeliveryOutcome::NotWritten,
        "選択肢が出ていない時のキー"
    );
    terminal.type_in("書きかけ");
    terminal.wait_for("❯ 書きかけ");
    assert_eq!(
        screen.reply(
            &done,
            Answer::Text {
                text: "1. 次\n2. その次".into()
            }
        ),
        DeliveryOutcome::DraftInTerminal
    );
}

#[test]
fn 画面側が落ちても_cli_は動き続け_つなぎ直すと未処理が残っている() {
    let (terminal, mut screen) = claude();
    terminal.type_in("ask\r");
    let item = screen.item();
    screen.bridge.kill().unwrap();
    drop(screen);

    let mut again = Screen::open(&terminal.dir);
    let (sessions, items) = again.snapshot();
    assert_eq!((sessions, &items[0].id), (1, &item.id));
    assert_eq!(
        again.reply(&items[0], selections(vec![choose(&[0], None)])),
        DeliveryOutcome::Delivered
    );
    terminal.wait_for("回答: りんご");
}

#[test]
fn 稼働状況と利用者の送信が伝わる() {
    let (terminal, screen) = claude();
    terminal.type_in("ask\r");
    screen.wait(|message| matches!(message, AgentMessage::Submitted { .. }).then_some(()));
    for expected in [
        SessionActivity::Waiting,
        SessionActivity::Working,
        SessionActivity::Idle,
    ] {
        screen.wait(|message| match message {
            AgentMessage::SessionChanged { session } => {
                (session.activity == expected).then_some(())
            }
            _ => None,
        });
        if expected == SessionActivity::Waiting {
            terminal.wait_for("好きな果物は？");
            terminal.type_in("1");
        }
    }
}

#[test]
fn セッションがなくなるか画面側が閉じたら_bridge_は終わる() {
    let (terminal, mut screen) = claude();
    pty::signal(&terminal.child, libc::SIGHUP);
    screen.wait(|message| matches!(message, AgentMessage::SessionEnded { .. }).then_some(()));
    assert!(screen.exit());

    let (_terminal, mut screen) = claude();
    screen.input = None;
    assert!(screen.exit());

    let empty = std::env::temp_dir().join(format!("perch-empty-{}", std::process::id()));
    let mut screen = Screen::open(&empty);
    assert_eq!(screen.snapshot(), (0, vec![]));
    assert!(screen.exit());
}

#[test]
fn 番号で始まる指示を_選択肢と取り違えずに送る() {
    let (terminal, mut screen) = claude();
    terminal.type_in("こんにちは\r");
    let done = screen.item();
    let text = "1. これ\n2. あれ".to_owned();
    assert_eq!(
        screen.reply(&done, Answer::Text { text }),
        DeliveryOutcome::Delivered
    );
}
