//! CLI ごとに違う Hook の内容を、Perch が扱う出来事へそろえる。

use std::path::PathBuf;

use perch_proto::{Body, Cli, ItemDetail, Question, QuestionOption};
use serde_json::{Value, json};

#[derive(Debug, PartialEq)]
pub enum Signal {
    /// 会話が始まった、または最初からやり直した。
    Started,
    /// CLI が利用者の入力を受け取り、動き始めた。
    Prompted,
    Asked(Ask),
    /// 質問や承認の結果が出て、ツールが動いた。
    ToolRan {
        key: String,
    },
    Finished {
        message: String,
    },
    Failed {
        message: String,
    },
    Interrupted,
}

#[derive(Debug, PartialEq)]
pub struct Ask {
    /// 同じツール呼び出しの `ToolRan` と結び付ける。
    pub key: String,
    pub detail: ItemDetail,
    pub summary: String,
    pub body: Option<Body>,
    /// 直前の説明を取り出せる会話記録。
    pub transcript: Option<PathBuf>,
}

pub fn read(cli: Cli, event: &Value) -> Option<Signal> {
    match cli {
        Cli::Claude => claude(event),
        Cli::Antigravity | Cli::Codex | Cli::Kiro => None,
    }
}

/// `--settings` で渡す Hook。利用者の設定ファイルは変えない。
pub fn claude_settings(program: &str) -> Value {
    let command = format!("{} hook claude", shell_quote(program));
    let hook = json!([{ "hooks": [{ "type": "command", "command": command, "timeout": 5 }] }]);
    let hooks: serde_json::Map<_, _> = CLAUDE_EVENTS
        .iter()
        .map(|event| ((*event).to_owned(), hook.clone()))
        .collect();
    json!({ "hooks": hooks })
}

const CLAUDE_EVENTS: [&str; 8] = [
    "SessionStart",
    "UserPromptSubmit",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "Stop",
    "StopFailure",
    "Interrupt",
];

fn claude(event: &Value) -> Option<Signal> {
    Some(match text(event, "hook_event_name").as_str() {
        "SessionStart" => Signal::Started,
        "UserPromptSubmit" => Signal::Prompted,
        "PermissionRequest" => Signal::Asked(ask(event)),
        "PostToolUse" | "PostToolUseFailure" => Signal::ToolRan { key: key(event) },
        // 裏の作業が残っている間は、終わりではない。
        "Stop"
            if event["background_tasks"]
                .as_array()
                .is_some_and(|tasks| !tasks.is_empty()) =>
        {
            return None;
        }
        "Stop" => Signal::Finished {
            message: text(event, "last_assistant_message"),
        },
        "StopFailure" => Signal::Failed {
            message: text(event, "last_assistant_message"),
        },
        "Interrupt" => Signal::Interrupted,
        _ => return None,
    })
}

fn ask(event: &Value) -> Ask {
    let tool = text(event, "tool_name");
    let input = &event["tool_input"];
    let questions = questions(&input["questions"]);
    let (detail, summary, body) = match tool.as_str() {
        "AskUserQuestion" if !questions.is_empty() => {
            let summary = questions[0].text.clone();
            (ItemDetail::Question { questions }, summary, None)
        }
        "ExitPlanMode" => {
            let plan = text(input, "plan");
            let summary = first_line(&plan).unwrap_or("計画の確認").to_owned();
            (ItemDetail::Plan, summary, markdown(plan))
        }
        _ => {
            let command = subject(input);
            let summary = [text(input, "description"), command.clone()]
                .into_iter()
                .find_map(|text| first_line(&text).map(str::to_owned))
                .unwrap_or_else(|| tool.clone());
            (ItemDetail::Approval { tool, command }, summary, None)
        }
    };
    Ask {
        key: key(event),
        transcript: matches!(detail, ItemDetail::Question { .. })
            .then(|| text(event, "transcript_path"))
            .filter(|path| !path.is_empty())
            .map(PathBuf::from),
        detail,
        summary,
        body,
    }
}

fn questions(value: &Value) -> Vec<Question> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    list(value)
        .iter()
        .map(|question| Question {
            header: text(question, "header"),
            text: text(question, "question"),
            multi_select: question["multiSelect"] == true,
            options: list(&question["options"])
                .iter()
                .map(|option| QuestionOption {
                    label: text(option, "label"),
                    description: Some(text(option, "description"))
                        .filter(|description| !description.is_empty()),
                })
                .collect(),
        })
        .collect()
}

/// 何を許可するのか。知らないツールでは、入力をすべて見せて判断を任せる。
fn subject(input: &Value) -> String {
    ["command", "file_path", "notebook_path", "url", "query"]
        .iter()
        .find_map(|field| input[*field].as_str())
        .map_or_else(
            || serde_json::to_string_pretty(input).unwrap_or_default(),
            str::to_owned,
        )
}

/// 回答後の入力には回答が書き足されるので、それを除いて比べる。
fn key(event: &Value) -> String {
    let mut input = event["tool_input"].clone();
    if let Some(input) = input.as_object_mut() {
        input.remove("answers");
        input.remove("annotations");
    }
    format!("{} {input}", text(event, "tool_name"))
}

pub fn first_line(text: &str) -> Option<&str> {
    text.lines()
        .map(|line| line.trim_start_matches('#').trim())
        .find(|line| !line.is_empty())
}

pub fn markdown(text: String) -> Option<Body> {
    (!text.trim().is_empty()).then_some(Body::Markdown { text })
}

fn text(value: &Value, field: &str) -> String {
    value[field].as_str().unwrap_or_default().to_owned()
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(event: Value) -> Ask {
        match read(Cli::Claude, &event) {
            Some(Signal::Asked(ask)) => ask,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn 質問と回答後の知らせは同じ鍵になる() {
        let questions = json!([{ "question": "果物は？", "header": "果物", "multiSelect": false,
            "options": [{ "label": "りんご", "description": "赤い" }, { "label": "ぶどう" }] }]);
        let ask = asked(json!({
            "hook_event_name": "PermissionRequest", "tool_name": "AskUserQuestion",
            "tool_input": { "questions": questions },
        }));
        let ItemDetail::Question {
            questions: read_back,
        } = &ask.detail
        else {
            panic!("{:?}", ask.detail)
        };
        assert_eq!(read_back[0].options[1].label, "ぶどう");
        let ran = read(
            Cli::Claude,
            &json!({
                "hook_event_name": "PostToolUse", "tool_name": "AskUserQuestion",
                "tool_input": { "questions": questions, "answers": { "果物は？": "ぶどう" }, "annotations": {} },
            }),
        );
        assert_eq!(ran, Some(Signal::ToolRan { key: ask.key }));
    }

    #[test]
    fn 承認には実行する中身を必ず入れる() {
        for (input, command) in [
            (
                json!({ "command": "rm -rf x", "description": "片付け" }),
                "rm -rf x",
            ),
            (
                json!({ "file_path": "/a/b.txt", "content": "a" }),
                "/a/b.txt",
            ),
            (json!({ "id": 7 }), "{\n  \"id\": 7\n}"),
        ] {
            let ask = asked(json!({
                "hook_event_name": "PermissionRequest", "tool_name": "X", "tool_input": input,
            }));
            assert_eq!(
                ask.detail,
                ItemDetail::Approval {
                    tool: "X".into(),
                    command: command.into()
                }
            );
        }
    }

    #[test]
    fn 裏の作業が残る_stop_は完了にしない() {
        let stop = |tasks: Value| json!({ "hook_event_name": "Stop", "last_assistant_message": "済", "background_tasks": tasks });
        assert_eq!(read(Cli::Claude, &stop(json!([{ "id": "1" }]))), None);
        assert_eq!(
            read(Cli::Claude, &stop(json!([]))),
            Some(Signal::Finished {
                message: "済".into()
            })
        );
    }
}
