//! Hook で中身が渡らない CLI のために、画面に出ているダイアログを読む。

use perch_proto::{ItemDetail, Question, QuestionOption};

use crate::menu::{Menu, region};

#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    pub detail: ItemDetail,
    pub summary: String,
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
    })
}

pub fn is_antigravity_yes(label: &str) -> bool {
    label == "Yes, run command"
}

pub fn is_antigravity_no(label: &str) -> bool {
    label == "No, cancel"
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
