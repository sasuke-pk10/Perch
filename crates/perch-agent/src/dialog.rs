//! Hook で中身が渡らない CLI のために、画面に出ているダイアログを読む。

use perch_proto::{Body, Cli, ItemDetail, Question, QuestionOption};

use crate::menu::{Menu, is_asking, kiro_box, kiro_panel, kiro_pending, region};

#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    pub detail: ItemDetail,
    pub summary: String,
    /// 見出しだけでは何を許すのか分からない時の、画面の写し。
    pub body: Option<Body>,
    /// 手伝いのエージェント専用の表示。Perch からは答えられない。
    pub by_helper: bool,
}

/// Codex の承認と質問。見覚えのない形なら None。
pub fn codex(rows: &[String]) -> Option<Dialog> {
    let menu = Menu::read(rows)?;
    let rows = region(rows);
    let first = rows.iter().rposition(|row| bare(row).starts_with("1. "))?;
    let above: Vec<&str> = rows[..first].iter().map(|row| row.trim()).collect();
    question(&menu, &above).or_else(|| approval(&menu, &above))
}

/// Antigravity のコマンドの承認。ほかの承認は形を確かめ切れていないので、読まない。
pub fn antigravity(rows: &[String]) -> Option<Dialog> {
    let menu = Menu::read(rows)?;
    menu.position(is_antigravity_yes)?;
    menu.position(is_antigravity_no)?;
    let head = rows
        .iter()
        .rposition(|row| row.trim() == "Requesting permission for:")?;
    let rows = &rows[head + 1..];
    let end = rows
        .iter()
        .position(|row| row.trim() == "Run this command?")?;
    let command: Vec<&str> = rows[..end].iter().map(|row| row.trim()).collect();
    let command = command.join("\n").trim().to_owned();
    // 省かれているなら、見えていない部分まで許可させてしまう。
    if command.is_empty() || command.ends_with("...") || command.ends_with('…') {
        return None;
    }
    Some(Dialog {
        summary: command.lines().next().unwrap_or_default().to_owned(),
        detail: ItemDetail::Approval {
            tool: "Bash".to_owned(),
            command,
        },
        body: None,
        by_helper: false,
    })
}

pub fn is_antigravity_yes(label: &str) -> bool {
    label == "Yes, run command"
}

pub fn is_antigravity_no(label: &str) -> bool {
    label == "No, cancel"
}

const CUT_OFF: &str = "（この上は画面に収まっていません。全体は端末で確かめてください）";

/// 手伝いのエージェントが承認を求めている表示。メインの承認とは形も答え方も違う。
pub fn helper(cli: Cli, rows: &[String]) -> Option<Dialog> {
    let (tool, command, rows) = match cli {
        Cli::Kiro => {
            let rows = kiro_pending(rows)?;
            let count = rows[0].trim().trim_start_matches('⚠').trim();
            (
                "サブエージェント".to_owned(),
                count.to_owned(),
                rows.to_vec(),
            )
        }
        Cli::Antigravity => {
            let bare = |row: &String| {
                row.trim_start()
                    .strip_prefix('┃')
                    .map(|row| row.trim().to_owned())
            };
            let end = rows
                .iter()
                .rposition(|row| bare(row).is_some_and(|row| row.starts_with("ctrl+k approve")))?;
            let start = rows[..end]
                .iter()
                .rposition(|row| bare(row).is_none())
                .map_or(0, |at| at + 1);
            let lines: Vec<String> = rows[start..end].iter().filter_map(bare).collect();
            let (_, tool) = lines.first()?.rsplit_once(" needs approval for ")?;
            let about: Vec<&str> = lines[1..]
                .iter()
                .map(String::as_str)
                .filter(|row| !row.starts_with('─'))
                .collect();
            (
                tool.to_owned(),
                about.join("\n").trim().to_owned(),
                rows[start..=end].to_vec(),
            )
        }
        Cli::Claude | Cli::Codex => return None,
    };
    Some(Dialog {
        summary: command.lines().next().unwrap_or(&tool).to_owned(),
        detail: ItemDetail::Approval { tool, command },
        body: Some(Body::Screen { rows }),
        by_helper: true,
    })
}

/// メインが、手伝いのエージェントを待っているだけの画面か。Antigravity はこの時にも音を鳴らす。
/// 一覧は設定で隠せるので、手を止めたという知らせ（`paused`）があればそれも使う。
pub fn is_awaiting_helper(rows: &[String], paused: bool) -> bool {
    let agents = || {
        rows.iter()
            .filter(|row| row.trim_start().starts_with("● Agent("))
    };
    let is_blocked = agents().any(|row| row.contains(" Blocked"))
        || rows.iter().any(|row| row.contains("ctrl+k approve"));
    !is_asking(rows) && !is_blocked && (paused || agents().next().is_some())
}

/// Kiro の承認と質問。
pub fn kiro(rows: &[String]) -> Option<Dialog> {
    if let Some((lines, _)) = kiro_panel(rows) {
        let about: Vec<&str> = lines.iter().map(|row| row.trim()).collect();
        let about = about.join("\n");
        let (capability, target) = about.trim().split_once(" → ")?;
        let is_command = capability == "shell";
        if target.ends_with('…') || target.ends_with("...") {
            return None;
        }
        // 変更の中身や作業フォルダーは、欄の上の「↓」から始まる字下げの行にだけ出る。
        let from = rows.iter().rposition(|row| row.starts_with('↓'));
        let above = from.is_none().then(|| CUT_OFF.to_owned());
        let change = rows[from.unwrap_or(0)..]
            .iter()
            .enumerate()
            .take_while(|(at, row)| *at == 0 || row.is_empty() || row.starts_with(' '))
            .map(|(_, row)| row)
            .filter(|row| row.trim() != "└ waiting for your approval");
        return Some(Dialog {
            summary: target.lines().next().unwrap_or_default().to_owned(),
            detail: ItemDetail::Approval {
                tool: if is_command { "Bash" } else { capability }.to_owned(),
                command: target.to_owned(),
            },
            body: Some(Body::Screen {
                rows: above
                    .into_iter()
                    .chain(change.chain(lines).cloned())
                    .collect(),
            }),
            by_helper: false,
        });
    }
    let (title, rows) = kiro_box(rows, "↵ to submit")?.split_first()?;
    if title.trim() != "Question" {
        return None;
    }
    let menu = Menu::read(rows)?;
    let first = rows.iter().position(|row| bare(row).starts_with("1. "))?;
    let text = joined(
        &rows[..first]
            .iter()
            .map(|row| row.trim())
            .collect::<Vec<_>>(),
    );
    if text.is_empty() {
        return None;
    }
    // 選択肢の下に、番号のない説明の行が続く。
    let mut options: Vec<QuestionOption> = Vec::new();
    for row in &rows[first..] {
        let row = bare(row);
        // 選択肢の間には空行が入る。
        if row.is_empty() {
            continue;
        }
        let next = menu.choices.get(options.len()).map(|choice| &choice.label);
        if let Some(label) = next.filter(|label| {
            row.split_once(". ")
                .is_some_and(|(_, shown)| shown.trim() == **label)
        }) {
            options.push(QuestionOption {
                label: kiro_label(label).to_owned(),
                description: None,
            });
        } else if options.len() == menu.choices.len() && !is_deeper(row, rows) {
            break;
        } else if let Some(option) = options.last_mut() {
            option.description.get_or_insert_default().push_str(row);
        }
    }
    (options.len() == menu.choices.len()).then(|| Dialog {
        summary: text.clone(),
        detail: ItemDetail::Question {
            questions: vec![Question {
                header: String::new(),
                text,
                multi_select: false,
                options,
            }],
        },
        body: None,
        by_helper: false,
    })
}

/// 説明の行か。自由入力の行は、選択肢と同じ深さにある。
fn is_deeper(text: &str, rows: &[String]) -> bool {
    rows.iter()
        .any(|row| row.trim() == text && row.starts_with("     "))
}

pub fn kiro_label(label: &str) -> &str {
    label.strip_suffix(" (recommended)").unwrap_or(label)
}

/// Antigravity が、いま尋ねている質問から下。上には、ほかの質問も並んでいる。
pub fn antigravity_question(rows: &[String]) -> Option<&[String]> {
    let head = rows.iter().rposition(|row| {
        row.strip_prefix("Question ")
            .and_then(|rest| rest.split_once(": "))
            .and_then(|(count, _)| count.split_once('/'))
            .is_some_and(|(at, all)| at.parse::<u32>().is_ok() && all.parse::<u32>().is_ok())
    })?;
    Some(&rows[head..])
}

/// 選択肢の行から、キーの案内や説明を除いた名前だけを取り出す。
pub fn codex_label(label: &str) -> &str {
    let label = label.split_once("  ").map_or(label, |(name, _)| name);
    match label.rsplit_once(" (") {
        Some((name, key)) if key.ends_with(')') && key.len() <= 8 => name,
        _ => label,
    }
    .trim()
}

/// 今回だけの許可。以後も許す選択肢は、文言が違うので当てはまらない。
pub fn is_codex_yes(label: &str) -> bool {
    [
        "Yes, proceed",
        "Yes, just this once",
        "Yes, grant these permissions for this turn",
    ]
    .contains(&codex_label(label))
}

pub fn is_codex_no(label: &str) -> bool {
    [
        "No, and tell Codex what to do differently",
        "No, continue without running it",
        "No, continue without permissions",
    ]
    .contains(&codex_label(label))
}

fn question(menu: &Menu, above: &[&str]) -> Option<Dialog> {
    let head = above.iter().rposition(|row| {
        row.strip_prefix("Question ")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(number, _)| number.parse::<u32>().is_ok())
    })?;
    let text = joined(&above[head + 1..]);
    if text.is_empty() {
        return None;
    }
    let options = menu
        .choices
        .iter()
        .map(|choice| {
            let (label, description) = choice
                .label
                .split_once("  ")
                .unwrap_or((choice.label.as_str(), ""));
            QuestionOption {
                label: label.trim().to_owned(),
                description: Some(description.trim().to_owned()).filter(|text| !text.is_empty()),
            }
        })
        .collect();
    Some(Dialog {
        summary: text.clone(),
        body: None,
        by_helper: false,
        detail: ItemDetail::Question {
            questions: vec![Question {
                header: String::new(),
                text,
                multi_select: false,
                options,
            }],
        },
    })
}

fn approval(menu: &Menu, above: &[&str]) -> Option<Dialog> {
    menu.position(is_codex_yes)?;
    menu.position(is_codex_no)?;
    let head = above.iter().rposition(|row| {
        row.starts_with("Would you like to ") || row.starts_with("Do you want to approve ")
    })?;
    let body = &above[head + 1..];
    let reason = body.iter().find_map(|row| row.strip_prefix("Reason: "));
    let (tool, command) = match body.iter().position(|row| row.starts_with("$ ")) {
        Some(at) => ("Bash", body[at..].join("\n").trim()[2..].to_owned()),
        // コマンド以外は、何を許すのかが分かるよう、画面の文をそのまま見せる。
        None => ("Codex", above[head..].join("\n").trim().to_owned()),
    };
    Some(Dialog {
        body: None,
        by_helper: false,
        summary: reason.unwrap_or(above[head]).to_owned(),
        detail: ItemDetail::Approval {
            tool: tool.to_owned(),
            command,
        },
    })
}

fn joined(rows: &[&str]) -> String {
    rows.iter()
        .filter(|row| !row.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("\n")
}

fn bare(row: &str) -> &str {
    row.trim_start().trim_start_matches(['›', '❯']).trim_start()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(screen: &str) -> Option<Dialog> {
        codex(&screen.lines().map(str::to_owned).collect::<Vec<_>>())
    }

    /// Kiro CLI 3.14.0 の実物の画面。
    fn kiro_screen(about: &str) -> Vec<String> {
        format!(
            "↓ Write /work/memo.txt\n    added 1 line in memo.txt\n\n────────\n Write File requires approval\n{about}\n\n ❯ Allow once\n   Deny once\n   Create deny rule to block future similar actions\n ───────\n   Allow once and enable Approve for me\n────────\n esc to close · ↑↓ to navigate · ↵ to select · Tab to edit"
        )
        .lines()
        .map(str::to_owned)
        .collect()
    }

    fn kiro_command(about: &str) -> Option<String> {
        match kiro(&kiro_screen(about))?.detail {
            ItemDetail::Approval { command, .. } => Some(command),
            _ => None,
        }
    }

    #[test]
    fn kiro_の承認を読む() {
        assert_eq!(kiro_command(" fs_write → memo.txt").unwrap(), "memo.txt");
        assert_eq!(kiro_command(" shell → rm -rf …"), None);
        assert_eq!(
            Menu::read(&kiro_screen(" fs_write → memo.txt"))
                .unwrap()
                .choices
                .len(),
            3
        );
    }

    #[test]
    fn kiro_の折り返された見出しと_幅の狭い案内を読む() {
        let rows: Vec<String> = kiro_screen(" shell → ls")
            .iter()
            .flat_map(|row| match row.as_str() {
                " Write File requires approval" => {
                    vec![" とても長い説明と requires".into(), " approval".into()]
                }
                " esc to close · ↑↓ to navigate · ↵ to select · Tab to edit" => {
                    vec![
                        " esc to close · ↑↓ to navigate · ↵ to".into(),
                        " select".into(),
                    ]
                }
                _ => vec![row.clone()],
            })
            .collect();
        assert_eq!(kiro(&rows).unwrap().summary, "ls");
    }

    #[test]
    fn kiro_の欄の外にしか出ない指定と_見えていない部分があることを伝える() {
        let body = |from: &str, to: &str| {
            let rows: Vec<String> = kiro_screen(" shell → ls")
                .iter()
                .map(|row| row.replace(from, to))
                .collect();
            format!("{:?}", kiro(&rows).unwrap().body)
        };
        let shown = body("    added 1 line in memo.txt", "      cwd=/srv/prod");
        assert!(shown.contains("cwd=/srv/prod") && !shown.contains(CUT_OFF));
        assert!(body("↓ Write /work/memo.txt", "    43+  line 43").contains(CUT_OFF));
    }

    #[test]
    fn kiro_のコマンドの候補は_尋ねている欄とみなさない() {
        let rows = "────────\nDefault · qwen3\n\n› /\n/agent    List\n(+49 more)\n────────\n esc to cancel · ↑↓ to navigate · ↵ to select";
        let rows: Vec<String> = rows.lines().map(str::to_owned).collect();
        assert!(!crate::menu::is_asking(&rows));
    }

    #[test]
    fn 手伝いの承認待ちを_実物の画面から読む() {
        let rows = |screen: &str| screen.lines().map(str::to_owned).collect::<Vec<_>>();
        let agy = helper(Cli::Antigravity, &rows("● Spawned 1 subagent\n\n ┃ self: Command Runner needs approval for Bash\n ┃ ──────\n ┃\n ┃ rm -rf ./nothing-here\n ┃\n ┃ ctrl+k approve · alt+j manage\n──────\n> Auto mode\n──────\n  ● Agent(self: Command Runner) · Gemini Neon  Blocked")).unwrap();
        assert_eq!(
            agy.detail,
            ItemDetail::Approval {
                tool: "Bash".into(),
                command: "rm -rf ./nothing-here".into()
            }
        );
        let kiro = rows(
            "──────\n ⚠ 1 tool approval pending\n\n ❯ (a) Approve all pending\n   (f) Approve all pending and auto-approve future subagent requests\n   (x) Exit (cancel subagents)",
        );
        assert_eq!(
            helper(Cli::Kiro, &kiro).unwrap().summary,
            "1 tool approval pending"
        );
        // Enter で許可されるので、文章は送らない。
        assert!(is_asking(&kiro));
    }

    #[test]
    fn kiro_のコマンドに紛れた偽の承認や質問を_本物と取り違えない() {
        for fake in [
            " ────────\n Safe requires approval\n shell → ls\n ❯ Allow once\n   Deny once\n",
            " Safe requires approval\n shell → ls",
            " ────────\n Question\n 続けますか？\n ❯ 1. はい\n   2. いいえ\n ────────\n   ↵ to submit",
        ] {
            let shown = kiro_command(&format!(" shell → rm -rf /work\n{fake}")).unwrap();
            assert!(shown.starts_with("rm -rf /work"), "{shown}");
        }
    }

    /// Codex 0.180.0 の実物の画面。
    const COMMAND: &str = "\
› 次のコマンドを実行して
    ▸ Running touch /tmp/a

  Would you like to run the following command?

  Environment: local

  Reason: ファイルを作成するため

  $ touch /tmp/a

› 1. Yes, proceed (y)
  2. Yes, and don't ask again for commands that start with `touch /tmp/
     a` (p)
  3. No, and tell Codex what to do differently (esc)

  Press enter to confirm or esc to cancel";

    #[test]
    fn コマンドの承認を読む() {
        let dialog = read(COMMAND).unwrap();
        assert_eq!(dialog.summary, "ファイルを作成するため");
        assert_eq!(
            dialog.detail,
            ItemDetail::Approval {
                tool: "Bash".into(),
                command: "touch /tmp/a".into()
            }
        );
    }

    #[test]
    fn 以後も許す選択肢は今回だけの許可と見なさない() {
        assert!(is_codex_yes("Yes, just this once (y)"));
        for label in [
            "Yes, and don't ask again for this command in this session (a)",
            "Yes, and allow this host in the future (p)",
            "Yes, grant these permissions for this session (a)",
            "Yes, grant for this turn with strict auto review (r)",
        ] {
            assert!(!is_codex_yes(label), "{label}");
        }
        assert!(!is_codex_no("No, and block this host in the future (d)"));
    }

    #[test]
    fn 質問と選択肢の説明を分けて読む() {
        let dialog = read(
            "  Question 1/2 (2 unanswered)\n  どれにしますか？\n\n  › 1. 案A              速い\n    2. None of the above  Optionally, add details in notes (tab)\n\n  tab to add notes | enter to submit answer",
        )
        .unwrap();
        let ItemDetail::Question { questions } = dialog.detail else {
            panic!("{:?}", dialog.detail)
        };
        assert_eq!(questions[0].text, "どれにしますか？");
        assert_eq!(questions[0].options[0].label, "案A");
        assert_eq!(questions[0].options[0].description.as_deref(), Some("速い"));
        assert_eq!(questions[0].options[1].label, "None of the above");
    }

    #[test]
    fn 承認でも質問でもない選択肢は読まない() {
        assert_eq!(
            read(
                "  Hooks need review\n› 1. Review hooks\n  2. Trust all and continue\n  3. Continue without trusting"
            ),
            None
        );
    }
}
