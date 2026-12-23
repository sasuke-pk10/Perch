//! CLI の画面から、番号つきの選択肢を読み取る。

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    /// 複数選択の時だけ、印が付いているか。
    pub checked: Option<bool>,
}

/// `choices[0]` が画面の「1.」に当たる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    pub choices: Vec<Choice>,
    /// カーソルが選択肢の上にある時の位置。Submit などの上なら None。
    pub cursor: Option<usize>,
}

impl Menu {
    /// 画面の一番下にある選択肢を読む。会話の中の番号つきの文章は選ばない。
    pub fn read(rows: &[String]) -> Option<Self> {
        if let Some((_, options)) = kiro_panel(rows) {
            return Some(Self {
                cursor: options.iter().position(|row| is_marked(row)),
                choices: options
                    .iter()
                    .map(|row| Choice {
                        label: unmarked(row).to_owned(),
                        checked: None,
                    })
                    .collect(),
            });
        }
        let mut choices = Vec::new();
        let mut cursor = None;
        let mut marked = false;
        let mut expected = None;
        for row in region(rows).iter().rev() {
            // 「>」は引用にも使われるので、番号に付いている時だけ印とみなす。
            marked |= row.trim_start().starts_with(['❯', '›'])
                || row.trim_start().starts_with('>') && numbered(row).is_some();
            let Some((number, label)) = numbered(row) else {
                continue;
            };
            if expected.is_some_and(|expected| expected != number) {
                continue;
            }
            if row.trim_start().starts_with(MARKS) {
                cursor = Some(number - 1);
            }
            choices.push(choice(label));
            expected = Some(number - 1);
            if number == 1 {
                break;
            }
        }
        choices.reverse();
        (choices.len() >= 2 && expected == Some(0) && marked).then_some(Self { choices, cursor })
    }

    pub fn position(&self, accept: impl Fn(&str) -> bool) -> Option<usize> {
        let mut found = self
            .choices
            .iter()
            .enumerate()
            .filter(|(_, choice)| accept(&choice.label))
            .map(|(index, _)| index);
        let first = found.next()?;
        // 2つ以上当てはまるなら、どちらを指すか決められない。
        found.next().is_none().then_some(first)
    }
}

/// Kiro の承認。選択肢に番号がなく、番号キーも効かない。何を許すかの行と、選択肢の行に分ける。
pub fn kiro_panel(rows: &[String]) -> Option<(&[String], &[String])> {
    let rows = kiro_box(rows, "↵ to select")?;
    // 見出しはエージェントが書いた説明を含み、長いと折り返される。
    let mut title = String::new();
    let end = rows.iter().position(|row| {
        title = format!("{title} {}", row.trim());
        title.ends_with(" requires approval")
    })?;
    let rows = &rows[end + 1..];
    // 許す内容に選択肢と同じ文が含まれていても、本物はいちばん下にある。
    let first = rows.iter().rposition(|row| unmarked(row) == "Allow once")?;
    let count = rows[first..]
        .iter()
        .position(|row| row.trim().is_empty() || row.trim_start().starts_with('─'))
        .unwrap_or(rows.len() - first);
    let options = &rows[first..first + count];
    let is_whole = options.iter().any(|row| is_marked(row))
        && options.iter().any(|row| unmarked(row) == "Deny once");
    is_whole.then_some((&rows[..first], options))
}

/// Kiro が尋ねる欄の中身。中の行は必ず字下げされるので、行頭からの罫線はコマンドなどでは偽れない。
pub fn kiro_box<'a>(rows: &'a [String], footer: &str) -> Option<&'a [String]> {
    let end = rows.iter().rposition(|row| row.starts_with('─'))?;
    let below = &rows[end + 1..];
    let is_inside = |row: &String| row.trim().is_empty() || row.starts_with(' ');
    if !squeeze(&below.concat()).contains(&squeeze(footer)) || !below.iter().all(is_inside) {
        return None;
    }
    let start = rows[..end].iter().rposition(|row| row.starts_with('─'))?;
    let rows = &rows[start + 1..end];
    // 「/」で出る候補の一覧も同じ案内を持つが、入力欄と候補は行頭から始まる。
    rows.iter().all(is_inside).then_some(rows)
}

/// Kiro が答えを待っているか。中身を読めない形でも分かる。
pub fn kiro_asks(rows: &[String]) -> bool {
    kiro_pending(rows).is_some()
        || ["↵ to select", "↵ to submit"]
            .iter()
            .any(|footer| kiro_box(rows, footer).is_some())
}

/// 手伝いのエージェントの承認待ち。Enter だけで、保留中のものがすべて許可される。
pub fn kiro_pending(rows: &[String]) -> Option<&[String]> {
    let first = rows
        .iter()
        .rposition(|row| unmarked(row).starts_with("(a) Approve all pending"))?;
    let head = rows[..first].iter().rposition(|row| {
        row.trim_start().starts_with('⚠') && row.contains("approval") && row.contains("pending")
    })?;
    let is_open = rows[first..].iter().all(|row| !row.starts_with('›'));
    is_open.then_some(&rows[head..])
}

/// この画面に文章や Enter を送ると、何かを選んでしまうか。
pub fn is_asking(rows: &[String]) -> bool {
    Menu::read(rows).is_some() || kiro_asks(rows)
}

fn is_marked(row: &str) -> bool {
    row.trim_start().starts_with('❯')
}

fn unmarked(row: &str) -> &str {
    row.trim_start().trim_start_matches('❯').trim()
}

/// 入力欄や過去の発言は行頭から始まる。それより下だけが、いま出ている選択肢になりうる。
pub fn region(rows: &[String]) -> &[String] {
    let start = rows
        .iter()
        .rposition(|row| {
            let is_input = row.starts_with(['❯', '›']) || row == ">" || row.starts_with("> ");
            is_input && numbered(row).is_none()
        })
        .map_or(0, |row| row + 1);
    &rows[start..]
}

/// 順に Claude Code、Codex、Antigravity の印。
const MARKS: [char; 3] = ['❯', '›', '>'];

fn numbered(row: &str) -> Option<(usize, &str)> {
    let row = row.trim_start().trim_start_matches(MARKS).trim_start();
    let (number, label) = row.split_once(". ")?;
    let number = number.parse().ok().filter(|number| *number > 0)?;
    Some((number, label.trim()))
}

fn choice(label: &str) -> Choice {
    let boxed = label
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .filter(|(mark, _)| mark.chars().count() == 1);
    match boxed {
        Some((mark, label)) => Choice {
            label: label.trim().to_owned(),
            checked: Some(mark != " "),
        },
        None => Choice {
            label: label.to_owned(),
            checked: None,
        },
    }
}

/// 折り返しや切り詰めの違いを除いて、画面の表示と元の文を比べるための形。
pub fn squeeze(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '│' | '…'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(screen: &str) -> Option<Menu> {
        Menu::read(&screen.lines().map(str::to_owned).collect::<Vec<_>>())
    }

    fn labels(menu: &Menu) -> Vec<&str> {
        menu.choices
            .iter()
            .map(|choice| choice.label.as_str())
            .collect()
    }

    #[test]
    fn 説明文の行をはさんだ選択肢を読む() {
        let menu =
            read("  好きな果物は？\n    1. りんご\n       赤い\n  ❯ 2. ぶどう\n    3. Type something else\n  ↑/↓ to navigate")
                .unwrap();
        assert_eq!(labels(&menu), ["りんご", "ぶどう", "Type something else"]);
        assert_eq!(menu.cursor, Some(1));
    }

    #[test]
    fn 複数選択の印と_選択肢の外にあるカーソルを読む() {
        let menu = read("    1. [✔] 開発\n    2. [ ] 検証\n  ❯    Submit\n").unwrap();
        assert_eq!(
            menu.choices
                .iter()
                .map(|choice| choice.checked)
                .collect::<Vec<_>>(),
            [Some(true), Some(false)]
        );
        assert_eq!(menu.cursor, None);
    }

    #[test]
    fn 計画の中の番号つきの手順は選択肢に混ぜない() {
        let menu = read(
            "   1. README に追記\n   2. 確認\n   Would you like to proceed?\n   ❯ 1. Yes, and use auto mode\n     2. Yes, manually approve edits",
        )
        .unwrap();
        assert_eq!(
            labels(&menu),
            ["Yes, and use auto mode", "Yes, manually approve edits"]
        );
    }

    #[test]
    fn 会話の中の箇条書きは選択肢とみなさない() {
        assert_eq!(read("❯ 1. これをして\n  2. あれをして\n⏺ 了解\n❯\n"), None);
        assert_eq!(read("⏺ 手順です\n  1. 開く\n  2. 閉じる\n❯ \n"), None);
        assert_eq!(read("  1. 開く\n  2. 閉じる\n"), None);
    }

    #[test]
    fn 行頭に印が付く選択肢も読む() {
        let menu = read("  Allow command?\n› 1. Yes, proceed (y)\n  2. No (esc)\n").unwrap();
        assert_eq!(menu.cursor, Some(0));
    }
}
