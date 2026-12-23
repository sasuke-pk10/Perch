use std::{fs, path::Path};

use perch_proto::*;
use ts_rs::{Config, TS};

fn typescript() -> String {
    let config = Config::default();
    let mut out = String::from(
        "// crates/perch-proto から生成。直接編集せず、\n// `UPDATE_PROTOCOL=1 cargo test -p perch-proto` で作り直す。\n\n",
    );
    out += &format!("export const PROTOCOL_VERSION = {PROTOCOL_VERSION};\n");
    for declaration in [
        Cli::decl(&config),
        SessionActivity::decl(&config),
        Session::decl(&config),
        Body::decl(&config),
        QuestionOption::decl(&config),
        Question::decl(&config),
        ItemDetail::decl(&config),
        Item::decl(&config),
        Selection::decl(&config),
        TerminalKey::decl(&config),
        Answer::decl(&config),
        DeliveryOutcome::decl(&config),
        AgentMessage::decl(&config),
        UiMessage::decl(&config),
    ] {
        out += &format!("\nexport {declaration}\n");
    }
    out + "\nexport type ItemKind = Item['kind'];\n"
}

#[test]
fn ui_の型定義が最新である() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/inbox/protocol.ts");
    let expected = typescript();
    if std::env::var_os("UPDATE_PROTOCOL").is_some() {
        fs::write(&path, &expected).unwrap();
    }
    assert!(
        fs::read_to_string(&path).unwrap() == expected,
        "`UPDATE_PROTOCOL=1 cargo test -p perch-proto` で作り直してください"
    );
}

#[test]
fn 項目は種類ごとの中身を同じ階層に並べた_json_になる() {
    let item = Item {
        id: "i1".into(),
        session_id: "s1".into(),
        created_at: 1,
        summary: "確認".into(),
        body: None,
        replyable: true,
        resolved_in_terminal: None,
        detail: ItemDetail::Approval {
            tool: "Bash".into(),
            command: "ls".into(),
        },
    };
    let json = serde_json::json!({
        "id": "i1", "sessionId": "s1", "createdAt": 1, "summary": "確認",
        "replyable": true, "kind": "approval", "tool": "Bash", "command": "ls",
    });
    assert_eq!(serde_json::to_value(&item).unwrap(), json);
    assert_eq!(serde_json::from_value::<Item>(json).unwrap(), item);
}
