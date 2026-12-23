//! WSL 側の perch と Perch.exe が交わすメッセージ。1行に1つの JSON を流す。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Cli {
    Claude,
    Antigravity,
    Codex,
    Kiro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SessionActivity {
    Working,
    Waiting,
    Idle,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub cli: Cli,
    pub project: String,
    pub cwd: String,
    pub activity: SessionActivity,
}

/// `Screen` は端末の表示範囲の写しで、全文とは限らない。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Body {
    Markdown { text: String },
    Screen { rows: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub header: String,
    pub text: String,
    pub options: Vec<QuestionOption>,
    pub multi_select: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ItemDetail {
    Question { questions: Vec<Question> },
    Approval { tool: String, command: String },
    Plan,
    Waiting,
    Done,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub session_id: String,
    /// UNIX 時刻（ミリ秒）。
    #[ts(type = "number")]
    pub created_at: u64,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub body: Option<Body>,
    /// false なら Perch からは返せず、端末でだけ答えられる。
    pub replyable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub resolved_in_terminal: Option<bool>,
    #[serde(flatten)]
    pub detail: ItemDetail,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub option_indexes: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TerminalKey {
    Up,
    Down,
    Enter,
    Escape,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Answer {
    Selections {
        selections: Vec<Selection>,
    },
    /// 承認は、今回だけの最も狭い許可を選ぶ。それを特定できなければ書き込まない。
    Decision {
        approve: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        feedback: Option<String>,
    },
    Text {
        text: String,
    },
    /// `screen` は、利用者が見て選んだ画面の写し。変わっていたら送らない。
    Key {
        key: TerminalKey,
        screen: Vec<String>,
    },
}

/// `Unconfirmed` は入力を書き込んだが CLI が受け取った証拠がない状態。
/// `DraftInTerminal` は端末に書きかけの入力があり、書き込まなかった状態。
/// `NotWritten` は CLI が入力を受け取れず、書き込まなかった状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DeliveryOutcome {
    Delivered,
    Unconfirmed,
    DraftInTerminal,
    NotWritten,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AgentMessage {
    Snapshot {
        protocol: u32,
        sessions: Vec<Session>,
        items: Vec<Item>,
    },
    SessionChanged {
        session: Session,
    },
    SessionEnded {
        session_id: String,
    },
    ItemChanged {
        item: Item,
    },
    ItemRemoved {
        item_id: String,
    },
    Delivery {
        reply_id: String,
        item_id: String,
        outcome: DeliveryOutcome,
    },
    /// 利用者が端末で Enter を押した。Perch からの返答では流れない。
    Submitted {
        session_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UiMessage {
    Reply {
        reply_id: String,
        item_id: String,
        answer: Answer,
    },
    Dismiss {
        item_id: String,
    },
    /// Perch.exe がウィンドウを切り替えて完結する。WSL へは送らない。
    Jump {
        session_id: String,
    },
}
