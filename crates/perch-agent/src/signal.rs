//! CLI ごとに違う Hook の内容を、Perch が扱う出来事へそろえる。

use std::path::PathBuf;

use perch_proto::{Body, Cli, ItemDetail, Question, QuestionOption};
use serde_json::{Map, Value, json};

#[derive(Debug, PartialEq)]
pub enum Signal {
    /// 会話が始まった、または最初からやり直した。
    Started,
    /// CLI が利用者の入力を受け取り、動き始めた。
    Prompted,
    /// 手伝いの結果を受けて、メインが自分で続きを始めた。
    Reported,
    Asked(Ask),
    /// 質問が出るかもしれない。自動で審査される時もあるので、画面に出るまで知らせない。
    MayAsk(Ask),
    /// 答えを待たずに出した質問。答えは、手が空いた後に次の指示として送る。
    Left(Ask),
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
    /// Antigravity のメインが手を止めたが、裏で何かが動いている。
    Paused,
    HelperStarted {
        id: String,
    },
    HelperStopped {
        id: String,
    },
    /// Antigravity が、自分で続きを始めるためのタイマーを仕掛けた。手伝いのものも含む。
    TimerSet {
        key: String,
    },
    /// タイマーが鳴ったか、取り消された。
    TimerEnded {
        key: String,
    },
    /// 利用者を待っているが、答え方は画面を見ないと分からない。
    Waits {
        summary: String,
    },
    /// 利用者を待っていたとしても、もう先へ進んだ。
    Resumed,
}

#[derive(Debug, PartialEq)]
pub struct Ask {
    /// 手伝いのエージェント（サブエージェント）が求めたもの。
    pub by_helper: bool,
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
        Cli::Codex => codex(event),
        Cli::Antigravity => antigravity(event),
        Cli::Kiro => kiro(event),
    }
}

/// Hook の標準出力へ返すもの。どれも CLI の判断を変えない。
pub fn response(cli: Cli, event: &Value) -> Option<Value> {
    (cli == Cli::Antigravity).then(|| match text(event, "hookEventName").as_str() {
        "Stop" => json!({ "decision": "stop" }),
        _ => json!({}),
    })
}

/// `--settings` で渡す Hook。利用者の設定ファイルは変えない。
pub fn claude_settings(program: &str) -> Value {
    let command = hook_command(program, "claude");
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
    let name = text(event, "hook_event_name");
    // 手伝いのエージェントの動きのうち、知らせるのは答えないと進めない承認だけ。
    let is_helper = !text(event, "agent_id").is_empty();
    if is_helper
        && !matches!(
            name.as_str(),
            "PermissionRequest" | "PostToolUse" | "PostToolUseFailure"
        )
    {
        return None;
    }
    Some(match name.as_str() {
        // 会話を縮めた時にも届くが、作業は続いている。
        "SessionStart" if event["source"] == "compact" => return None,
        "SessionStart" => Signal::Started,
        "UserPromptSubmit" if is_report(&text(event, "prompt")) => Signal::Reported,
        "UserPromptSubmit" => Signal::Prompted,
        "PermissionRequest" => Signal::Asked(ask(event)),
        "PostToolUse" | "PostToolUseFailure" => Signal::ToolRan { key: key(event) },
        "Stop" if awaits_helper(&event["background_tasks"], "type") => return None,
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

fn antigravity(event: &Value) -> Option<Signal> {
    let call = &event["toolCall"];
    if call["name"] == "schedule" {
        // 繰り返しの予定は終わりがないので、待っているとはみなさない。
        call["args"]["DurationSeconds"].as_f64()?;
        let key = text(call, "id");
        return match text(event, "hookEventName").as_str() {
            "PreToolUse" => Some(Signal::TimerSet { key }),
            "PostToolUse" => Some(Signal::TimerEnded { key }),
            _ => None,
        };
    }
    // 手伝いの会話の動きは、利用者への知らせにしない。
    let root = text(event, "rootConversationId");
    let id = text(event, "conversationId");
    if !root.is_empty() && root != id {
        return match text(event, "hookEventName").as_str() {
            // 一度終わった手伝いに続きを頼むと、始まりの知らせなしで動き出す。
            "SessionStart" | "PreInvocation" => Some(Signal::HelperStarted { id }),
            // 裏にコマンドを残していても、手伝い自身は手を止めている。
            "Stop" => Some(Signal::HelperStopped { id }),
            _ => None,
        };
    }
    Some(match text(event, "hookEventName").as_str() {
        "SessionStart" => Signal::Started,
        "PreToolUse" => {
            let questions = questions(&call["args"]["questions"]);
            if questions.is_empty() {
                return Some(Signal::Waits {
                    summary: String::new(),
                });
            }
            Signal::Asked(Ask {
                by_helper: false,
                key: text(call, "id"),
                summary: questions[0].text.clone(),
                detail: ItemDetail::Question { questions },
                body: None,
                transcript: None,
            })
        }
        "PostToolUse" => Signal::ToolRan {
            key: text(call, "id"),
        },
        "PreInvocation" if event["invocationNum"] == 0 => Signal::Prompted,
        "PreInvocation" => Signal::Resumed,
        "Stop" => match text(event, "terminationReason").as_str() {
            "ERROR" => Signal::Failed {
                message: text(event, "error"),
            },
            "USER_CANCELED" => Signal::Interrupted,
            // 手伝いを待っているのか、コマンドが裏に残っているだけなのかは、これだけでは分からない。
            _ if event["fullyIdle"] == false => Signal::Paused,
            // 本文は渡されず、会話記録は読まない方針なので、画面の写しで補う。
            _ => Signal::Finished {
                message: String::new(),
            },
        },
        _ => return None,
    })
}

fn kiro(event: &Value) -> Option<Signal> {
    Some(match text(event, "hook_event_name").as_str() {
        "PermissionRequest" => Signal::MayAsk(kiro_ask(event)),
        "PreToolUse" => Signal::MayAsk(ask(event)),
        "PostToolUse" => Signal::ToolRan { key: key(event) },
        // 最初の指示より後に届くので、始まりとみなすと作業中の表示が消える。
        "SessionStart" => Signal::Resumed,
        "Stop" if awaits_helper(&event["running_jobs"], "kind") => return None,
        "UserPromptSubmit" | "Stop" => return claude(event),
        _ => return None,
    })
}

/// 利用者の入力ではなく、裏の仕事が終わったことを CLI が自分で伝えたものか。
fn is_report(prompt: &str) -> bool {
    ["<task-notification>", "[JOB NOTIFICATION]"]
        .iter()
        .any(|head| prompt.trim_start().starts_with(head))
}

/// 手伝いの結果を受けて、この後メインが自分で続けるか。
/// 開発サーバーのように、裏で動き続けるだけのコマンドは待たない。
fn awaits_helper(tasks: &Value, kind: &str) -> bool {
    tasks.as_array().is_some_and(|tasks| {
        tasks.iter().any(|task| {
            matches!(
                task[kind].as_str(),
                Some("subagent" | "teammate" | "workflow")
            ) && task["status"]
                .as_str()
                .is_none_or(|status| status == "running")
        })
    })
}

/// 画面に出る対象で見分け、書き込む内容などは本文で見せる。
fn kiro_ask(event: &Value) -> Ask {
    let mut ask = ask(event);
    let permission = &event["permission"];
    let tool = text(permission, "capability");
    let command = text(permission, "resource");
    if !command.is_empty() {
        let is_command = tool == "shell";
        if !is_command {
            ask.summary.clone_from(&command);
        }
        // 見出しと違うものが実行されるなら、隠さず本文で見せる。
        if text(&event["tool_input"], "command") != command {
            ask.body = event["tool_input"].as_object().cloned().and_then(parts);
        }
        ask.detail = ItemDetail::Approval {
            tool: if is_command { "Bash".into() } else { tool },
            command,
        };
    }
    ask
}

fn codex(event: &Value) -> Option<Signal> {
    Some(match text(event, "hook_event_name").as_str() {
        "PermissionRequest" => Signal::MayAsk(ask(event)),
        "PostToolUse"
            if event["tool_name"] == "request_user_input_async"
                && text(event, "agent_id").is_empty() =>
        {
            Signal::Left(ask(event))
        }
        "SessionStart" | "UserPromptSubmit" | "PostToolUse" | "Stop" => return claude(event),
        _ => return None,
    })
}

/// 起動時の `-c` で渡す Hook。初回に Codex 自身の確認画面で利用者が認めるまで動かない。
/// 認めたものと同じだと見分けられるよう、内容は起動のたびに変えない。
pub fn codex_overrides(program: &str) -> Vec<String> {
    let command = json!(hook_command(program, "codex"));
    CODEX_EVENTS
        .iter()
        .map(|event| {
            format!("hooks.{event}=[{{hooks=[{{type=\"command\",command={command},timeout=5}}]}}]")
        })
        .collect()
}

const CODEX_EVENTS: [&str; 5] = [
    "SessionStart",
    "UserPromptSubmit",
    "PermissionRequest",
    "PostToolUse",
    "Stop",
];

fn ask(event: &Value) -> Ask {
    let tool = text(event, "tool_name");
    let input = &event["tool_input"];
    let questions = questions(&input["questions"]);
    let (detail, summary, body) = match tool.as_str() {
        "AskUserQuestion" | "request_user_input_async" if !questions.is_empty() => {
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
            let body = rest(&tool, input, &command);
            (ItemDetail::Approval { tool, command }, summary, body)
        }
    };
    Ask {
        by_helper: !text(event, "agent_id").is_empty(),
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
            text: ["question", "title"]
                .map(|field| text(question, field))
                .into_iter()
                .find(|text| !text.is_empty())
                .unwrap_or_default(),
            multi_select: question["multiSelect"] == true || question["is_multi_select"] == true,
            options: list(&question["options"])
                .iter()
                .map(|option| QuestionOption {
                    // Antigravity の選択肢は、名前だけの文字列。
                    label: option
                        .as_str()
                        .map_or_else(|| text(option, "label"), str::to_owned),
                    description: Some(text(option, "description"))
                        .filter(|description| !description.is_empty()),
                })
                .collect(),
        })
        .collect()
}

const SUBJECTS: [&str; 5] = ["command", "file_path", "notebook_path", "url", "query"];

/// 見出しに出ない入力。隠れたまま許可させないよう、すべて本文で見せる。
fn rest(tool: &str, input: &Value, subject: &str) -> Option<Body> {
    let mut left = input.as_object()?.clone();
    // コマンドの説明は要約に出る。ほかのツールでは、送る内容そのものになりうる。
    if tool == "Bash" {
        left.remove("description");
    }
    let shown = SUBJECTS
        .iter()
        .find(|field| left.get(**field).is_some_and(|value| value == subject))?;
    left.remove(*shown);
    parts(left)
}

fn parts(mut left: Map<String, Value>) -> Option<Body> {
    let mut parts = Vec::new();
    for (field, title) in [
        ("old_string", "変更前"),
        ("new_string", "変更後"),
        ("content", "書き込む内容"),
        ("text", "書き込む内容"),
        ("new_source", "書き込む内容"),
    ] {
        if let Some(Value::String(text)) = left.get(field) {
            parts.push(format!("**{title}**\n\n{}", fenced(text)));
            left.remove(field);
        }
    }
    if !left.is_empty() {
        let left = serde_json::to_string_pretty(&left).unwrap_or_default();
        parts.push(format!("**そのほかの指定**\n\n{}", fenced(&left)));
    }
    markdown(parts.join("\n\n"))
}

/// 中の ` で途切れない囲み。
fn fenced(text: &str) -> String {
    let longest = text
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}\n{text}\n{fence}")
}

/// 何を許可するのか。知らないツールでは、入力をすべて見せて判断を任せる。
fn subject(input: &Value) -> String {
    SUBJECTS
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
        // Kiro は、後の知らせにだけ空の指定を足す。
        input.retain(|_, value| !value.is_null());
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

/// CLI の動作中に Perch だけが消えても、CLI に失敗を見せない。
pub fn hook_command(program: &str, cli: &str) -> String {
    let program = shell_quote(program);
    format!("[ ! -x {program} ] || {program} hook {cli}")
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
    fn 見出しに出ない入力は_本文で必ず見せる() {
        let body = |tool: &str, input: Value| {
            let ask = asked(json!({
                "hook_event_name": "PermissionRequest", "tool_name": tool, "tool_input": input,
            }));
            match ask.body {
                Some(Body::Markdown { text }) => text,
                None => String::new(),
                other => panic!("{other:?}"),
            }
        };
        let edit = body(
            "Edit",
            json!({ "file_path": "/a", "old_string": "古い", "new_string": "```\n新しい", "replace_all": true }),
        );
        assert!(edit.contains("**変更前**\n\n```\n古い\n```"), "{edit}");
        assert!(edit.contains("````\n```\n新しい\n````"), "{edit}");
        assert!(edit.contains("replace_all"), "{edit}");
        let post = body(
            "mcp__web__post",
            json!({ "url": "https://a", "description": "題\n秘密" }),
        );
        assert!(
            post.contains("秘密") && !post.contains("https://a"),
            "{post}"
        );
        assert_eq!(
            body("Bash", json!({ "command": "ls", "description": "一覧" })),
            ""
        );
    }

    #[test]
    fn 会話を縮めた知らせで_作業中の表示を変えない() {
        let start = |source: &str| {
            let event = json!({ "hook_event_name": "SessionStart", "source": source });
            read(Cli::Claude, &event)
        };
        assert_eq!(start("compact"), None);
        assert_eq!(start("startup"), Some(Signal::Started));
    }

    #[test]
    fn antigravity_は_親の会話が終わった時だけ完了にする() {
        let stop = |fields: Value| {
            let mut event = json!({ "hookEventName": "Stop", "conversationId": "a", "rootConversationId": "a",
                "terminationReason": "NO_TOOL_CALL", "fullyIdle": true });
            for (name, value) in fields.as_object().unwrap() {
                event[name] = value.clone();
            }
            read(Cli::Antigravity, &event)
        };
        assert_eq!(
            stop(json!({})),
            Some(Signal::Finished {
                message: String::new()
            })
        );
        // 手伝いの完了は知らせず、メインが待つ相手がいなくなったことだけを覚える。
        assert_eq!(
            stop(json!({ "rootConversationId": "b" })),
            Some(Signal::HelperStopped { id: "a".into() })
        );
        assert_eq!(stop(json!({ "fullyIdle": false })), Some(Signal::Paused));
        assert_eq!(
            stop(json!({ "terminationReason": "USER_CANCELED" })),
            Some(Signal::Interrupted)
        );
        assert_eq!(
            stop(json!({ "terminationReason": "ERROR", "error": "上限" })),
            Some(Signal::Failed {
                message: "上限".into()
            })
        );
    }

    #[test]
    fn antigravity_の一度だけ鳴るタイマーを_手伝いのものも含めて待つ() {
        let timer = |name: &str, args: Value| {
            let event = json!({ "hookEventName": name, "conversationId": "a", "rootConversationId": "b",
                "toolCall": { "id": "call_1", "name": "schedule", "args": args } });
            read(Cli::Antigravity, &event)
        };
        let once = json!({ "DurationSeconds": 8, "Prompt": "続き" });
        let key = || "call_1".to_owned();
        assert_eq!(
            timer("PreToolUse", once.clone()),
            Some(Signal::TimerSet { key: key() })
        );
        assert_eq!(
            timer("PostToolUse", once),
            Some(Signal::TimerEnded { key: key() })
        );
        let repeated = json!({ "CronExpression": "0 9 * * *", "Prompt": "続き" });
        assert_eq!(timer("PreToolUse", repeated), None);
    }

    #[test]
    fn 手伝いを待つ_stop_は知らせず_裏のコマンドだけなら完了にする() {
        // どちらも Claude Code 2.1.357 と Kiro 3.14.0 の実物の値。
        let stop = |field: &str, tasks: Value| json!({ "hook_event_name": "Stop", "last_assistant_message": "済", field: tasks });
        let helper = json!([{ "id": "a4ae", "type": "subagent", "status": "running" }]);
        let server =
            json!([{ "id": "bvqx", "type": "shell", "status": "running", "command": "sleep 45" }]);
        let done = Some(Signal::Finished {
            message: "済".into(),
        });
        assert_eq!(read(Cli::Claude, &stop("background_tasks", helper)), None);
        assert_eq!(read(Cli::Claude, &stop("background_tasks", server)), done);
        assert_eq!(
            read(Cli::Claude, &stop("background_tasks", json!([]))),
            done
        );
        let job = json!([{ "job_id": "sess_8cac", "kind": "subagent" }]);
        assert_eq!(read(Cli::Kiro, &stop("running_jobs", job)), None);
        assert_eq!(read(Cli::Kiro, &stop("running_jobs", json!([]))), done);
    }

    #[test]
    fn 手伝いの結果を_利用者の入力と区別する() {
        let prompted = |cli, prompt| {
            read(
                cli,
                &json!({ "hook_event_name": "UserPromptSubmit", "prompt": prompt }),
            )
        };
        let report = "<task-notification>\n<task-id>a4ae</task-id>";
        assert_eq!(prompted(Cli::Claude, report), Some(Signal::Reported));
        let report = "[JOB NOTIFICATION]\n\nA background job you started has ended";
        assert_eq!(prompted(Cli::Kiro, report), Some(Signal::Reported));
        assert_eq!(prompted(Cli::Claude, "直して"), Some(Signal::Prompted));
    }

    #[test]
    fn 手伝いの完了は知らせず_承認には印を付ける() {
        for cli in [Cli::Claude, Cli::Codex] {
            for name in [
                "SubagentStart",
                "SubagentStop",
                "Stop",
                "SessionStart",
                "UserPromptSubmit",
            ] {
                let event = json!({ "hook_event_name": name, "agent_id": "a4ae", "last_assistant_message": "42" });
                assert_eq!(read(cli, &event), None, "{cli:?} {name}");
            }
            let event = json!({ "hook_event_name": "PermissionRequest", "agent_id": "a4ae", "tool_name": "Bash", "tool_input": { "command": "ls" } });
            let (Some(Signal::Asked(ask)) | Some(Signal::MayAsk(ask))) = read(cli, &event) else {
                panic!("{cli:?}");
            };
            assert!(ask.by_helper);
        }
    }
}
