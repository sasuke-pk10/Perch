//! 返答を、CLI の画面を確かめながらキー操作へ変える。
//! 画面が思ったとおりでなければ書き込まない。

use std::{
    thread,
    time::{Duration, Instant},
};

use perch_proto::{
    Answer, Body, Cli, DeliveryOutcome, Item, ItemDetail, Question, Selection, TerminalKey,
};

use crate::{
    control::{Refusal, Reply},
    dialog::{self, Dialog},
    inject::{self, Step},
    menu::{Menu, is_asking, kiro_asks, region, squeeze},
    screen::Snapshot,
    session::is_same_screen,
    signal::first_line,
};

const SCREEN_WITHIN: Duration = Duration::from_secs(2);
const STAYS_FOR: Duration = Duration::from_millis(600);
const LOOK_EVERY: Duration = Duration::from_millis(30);

pub trait Console {
    fn look(&self) -> Option<Snapshot>;
    fn write(&self, steps: Vec<Step>, keep_draft: bool) -> Reply;
}

/// 書き込めたら Ok。届いたかどうかは、呼び出し側が別に確かめる。
pub fn answer(
    console: &dyn Console,
    cli: Cli,
    item: &Item,
    rivals: &[Item],
    answer: &Answer,
) -> Result<(), DeliveryOutcome> {
    let mut hand = Hand {
        console,
        rivals,
        started: false,
    };
    match (&item.detail, answer) {
        (_, Answer::Key { key, screen }) => hand.key(item, *key, screen),
        (ItemDetail::Question { questions }, Answer::Selections { selections }) => {
            match (cli, &questions[..], &selections[..]) {
                (Cli::Codex, [question], [selection]) => hand.codex_question(question, selection),
                (Cli::Kiro, [question], [selection]) => hand.kiro_question(question, selection),
                (Cli::Antigravity, ..) => hand.antigravity_questions(questions, selections),
                _ => hand.questions(questions, selections),
            }
        }
        (ItemDetail::Approval { .. }, Answer::Decision { approve, feedback }) => {
            hand.approval(cli, item, *approve, feedback.as_deref())
        }
        (ItemDetail::Plan, Answer::Decision { approve, feedback }) => {
            hand.plan(cli, item, *approve, feedback.as_deref())
        }
        (ItemDetail::Done | ItemDetail::Error, Answer::Text { text }) => hand.text(text, true),
        (ItemDetail::Waiting, Answer::Text { text }) => hand.text(text, false),
        _ => Err(DeliveryOutcome::NotWritten),
    }
}

/// 選んだものを、次の指示として送る文章にする。
pub fn in_words(questions: &[Question], selections: &[Selection]) -> String {
    let answers: Vec<String> = questions
        .iter()
        .zip(selections)
        .map(|(question, selection)| {
            let chosen = selection
                .option_indexes
                .iter()
                .filter_map(|index| question.options.get(*index as usize))
                .map(|option| option.label.as_str());
            let text = selection.text.as_deref().map(str::trim);
            let answer: Vec<&str> = chosen.chain(text.filter(|text| !text.is_empty())).collect();
            (question.text.as_str(), answer.join("、"))
        })
        .filter(|(_, answer)| !answer.is_empty())
        .map(|(question, answer)| {
            if questions.len() == 1 {
                answer
            } else {
                format!("{question} → {answer}")
            }
        })
        .collect();
    answers.join("\n")
}

/// 承認を Hook で知らせてくれず、画面から読む CLI か。
pub fn reads_screen(cli: Cli) -> bool {
    matches!(cli, Cli::Codex | Cli::Antigravity | Cli::Kiro)
}

pub fn read_dialog(cli: Cli, rows: &[String]) -> Option<Dialog> {
    match cli {
        Cli::Codex => dialog::codex(rows),
        Cli::Antigravity => dialog::antigravity(rows).or_else(|| dialog::helper(cli, rows)),
        Cli::Kiro => dialog::kiro(rows).or_else(|| dialog::helper(cli, rows)),
        Cli::Claude => None,
    }
}

/// この項目の選択肢が、いま画面に出ているか。
pub fn is_shown(cli: Cli, item: &Item, rows: &[String]) -> bool {
    if !item.replyable {
        return dialog::helper(cli, rows)
            .is_some_and(|dialog| cli == Cli::Kiro || dialog.detail == item.detail);
    }
    let Some(menu) = Menu::read(rows) else {
        return false;
    };
    match &item.detail {
        ItemDetail::Question { questions } => {
            (questions.len() > 1 && submit(&menu).is_some())
                || questions
                    .iter()
                    .any(|question| shows_question(rows, &menu, question))
        }
        ItemDetail::Approval { tool, command } => {
            approve_once(cli, &menu).is_some()
                && if reads_screen(cli) {
                    read_dialog(cli, rows).is_some_and(|dialog| {
                        is_same_approval(cli, &item.detail, &dialog.detail)
                            && is_same_sight(item.body.as_ref(), dialog.body.as_ref())
                    })
                } else {
                    shows_approval(rows, tool, command)
                }
        }
        ItemDetail::Plan => approve_plan(cli, &menu).is_some(),
        ItemDetail::Waiting | ItemDetail::Done | ItemDetail::Error => false,
    }
}

struct Hand<'a> {
    console: &'a dyn Console,
    /// 同じ時に答えを待っている、ほかの項目。
    rivals: &'a [Item],
    /// 1文字でも書き込んだか。以後の失敗は「書き込んでいない」とは言えない。
    started: bool,
}

type Pressed<T = ()> = Result<T, DeliveryOutcome>;

impl Hand<'_> {
    fn questions(&mut self, questions: &[Question], selections: &[Selection]) -> Pressed {
        if questions.len() != selections.len() || questions.is_empty() {
            return self.give_up();
        }
        let single = questions.len() == 1;
        for (question, selection) in questions.iter().zip(selections) {
            let menu = self
                .expect(|rows, menu| shows_question(rows, menu, question).then(|| menu.clone()))?;
            let text = selection
                .text
                .as_deref()
                .filter(|text| !text.trim().is_empty());
            let own = question.options.len();
            let has_own = menu
                .choices
                .get(own)
                .is_some_and(|choice| choice.label.starts_with("Type something"));
            let wanted: Vec<usize> = selection
                .option_indexes
                .iter()
                .map(|index| *index as usize)
                .collect();
            if wanted.iter().any(|index| *index >= own) || (text.is_some() && !has_own) {
                return self.give_up();
            }
            if question.multi_select {
                self.check(question, &menu, &wanted)?;
                match text {
                    Some(text) => {
                        self.digit(own)?;
                        self.fill(own, text)?;
                        self.expect(|_, menu| menu.cursor.is_none().then_some(()))?;
                        self.press(b"\r")?;
                    }
                    None if single || menu.cursor.is_none() => {
                        if menu.cursor.is_some() {
                            self.press(b"\x1b[C")?;
                        }
                        self.expect(|_, menu| menu.cursor.is_none().then_some(()))?;
                        self.press(b"\r")?;
                    }
                    None => self.press(b"\x1b[C")?,
                }
            } else if let Some(text) = text {
                self.digit(own)?;
                self.expect(|_, menu| (menu.cursor == Some(own)).then_some(()))?;
                self.fill(own, text)?;
            } else if let [index] = wanted[..] {
                self.digit(index)?;
                self.confirm_if_needed(question, index)?;
            } else {
                return self.give_up();
            }
        }
        if !single {
            let position = self.expect(|_, menu| submit(menu))?;
            self.digit(position)?;
        }
        Ok(())
    }

    /// 番号で選ぶと次の質問へ進み、最後の質問に答えるとすべて送られる。
    fn antigravity_questions(
        &mut self,
        questions: &[Question],
        selections: &[Selection],
    ) -> Pressed {
        if questions.len() != selections.len() || questions.is_empty() {
            return self.give_up();
        }
        for (question, selection) in questions.iter().zip(selections) {
            let menu = self
                .expect(|rows, menu| shows_question(rows, menu, question).then(|| menu.clone()))?;
            let own = question.options.len();
            let has_own = menu
                .choices
                .get(own)
                .is_some_and(|choice| choice.label.starts_with("Write-in"));
            let text = selection
                .text
                .as_deref()
                .filter(|text| !text.trim().is_empty());
            let wanted: Vec<usize> = selection
                .option_indexes
                .iter()
                .map(|index| *index as usize)
                .collect();
            if wanted.iter().any(|index| *index >= own) || (text.is_some() && !has_own) {
                return self.give_up();
            }
            if question.multi_select {
                self.check(question, &menu, &wanted)?;
            }
            if let Some(text) = text {
                self.digit(own)?;
                self.wait_for(|seen| after_answer_mark(&seen.rows).is_some())?;
                self.paste(text, false)?;
                let start: String = squeeze(first_line(text).unwrap_or_default())
                    .chars()
                    .take(8)
                    .collect();
                self.wait_for(|seen| {
                    after_answer_mark(&seen.rows)
                        .is_some_and(|rows| squeeze(&rows.concat()).contains(&start))
                })?;
                self.enter()?;
            } else if question.multi_select {
                // 自由入力の欄にいると、Enter はその欄を開いてしまう。
                self.expect(|_, menu| (menu.cursor? < own).then_some(()))?;
                self.press(b"\r")?;
            } else if let [index] = wanted[..] {
                self.digit(index)?;
            } else {
                return self.give_up();
            }
        }
        Ok(())
    }

    fn check(&mut self, question: &Question, menu: &Menu, wanted: &[usize]) -> Pressed {
        for index in 0..question.options.len() {
            let want = Some(wanted.contains(&index));
            match menu.choices[index].checked {
                None => return self.give_up(),
                now if now == want => {}
                _ => {
                    self.digit(index)?;
                    self.expect(|_, menu| {
                        (menu.choices.get(index)?.checked == want).then_some(())
                    })?;
                }
            }
        }
        Ok(())
    }

    /// 番号で選んでも決まらず、カーソルだけが動く表示がある。
    fn confirm_if_needed(&mut self, question: &Question, index: usize) -> Pressed {
        let until = Instant::now() + STAYS_FOR;
        loop {
            let Some(seen) = self.console.look() else {
                return self.give_up();
            };
            let stays =
                Menu::read(&seen.rows).filter(|menu| shows_question(&seen.rows, menu, question));
            match stays {
                None => return Ok(()),
                Some(menu) if Instant::now() >= until => {
                    return if menu.cursor == Some(index) {
                        self.press(b"\r")
                    } else {
                        self.give_up()
                    };
                }
                Some(_) => thread::sleep(LOOK_EVERY),
            }
        }
    }

    fn approval(
        &mut self,
        cli: Cli,
        item: &Item,
        approve: bool,
        feedback: Option<&str>,
    ) -> Pressed {
        let menu = self.shown(cli, item)?;
        if !approve && reads_screen(cli) {
            return self.stopping_refusal(cli, item, &menu, feedback);
        }
        if approve {
            return match approve_once(cli, &menu) {
                Some(position) => self.choose(cli, item, position),
                None => self.give_up(),
            };
        }
        let Some(position) = menu.position(|label| label == "No") else {
            return self.give_up();
        };
        let Some(feedback) = feedback.filter(|text| !text.trim().is_empty()) else {
            return self.digit(position);
        };
        for _ in menu.cursor.unwrap_or(0)..position {
            self.press(b"\x1b[B")?;
        }
        self.expect(|_, menu| (menu.cursor == Some(position)).then_some(()))?;
        self.press(b"\t")?;
        self.expect(|_, menu| {
            menu.choices
                .get(position)?
                .label
                .starts_with("No, and tell")
                .then_some(())
        })?;
        self.fill(position, feedback)
    }

    /// 理由は次の指示として送る。Codex と Antigravity は拒否すると止まって入力を待つが、
    /// Kiro は作業を続け、すぐに次の承認を出すことがある。
    fn stopping_refusal(
        &mut self,
        cli: Cli,
        item: &Item,
        menu: &Menu,
        feedback: Option<&str>,
    ) -> Pressed {
        let is_no = match cli {
            Cli::Antigravity => dialog::is_antigravity_no,
            Cli::Kiro => |label: &str| label == "Deny once",
            _ => dialog::is_codex_no,
        };
        let Some(position) = menu.position(is_no) else {
            return self.give_up();
        };
        self.choose(cli, item, position)?;
        let Some(feedback) = feedback.filter(|text| !text.trim().is_empty()) else {
            return Ok(());
        };
        self.wait_for(|seen| !is_asking(&seen.rows))?;
        self.text(feedback, cli != Cli::Kiro)
    }

    fn choose(&mut self, cli: Cli, item: &Item, position: usize) -> Pressed {
        if cli != Cli::Kiro {
            return self.digit(position);
        }
        let at = |rows: &[String], menu: &Menu| menu.cursor.filter(|_| is_shown(cli, item, rows));
        self.move_to(position, at)?;
        self.press(b"\r")
    }

    /// 番号キーの効かない選択肢で、印を動かす。`at` は、同じ問いが出ている時だけ印の位置を返す。
    fn move_to(
        &mut self,
        position: usize,
        at: impl Fn(&[String], &Menu) -> Option<usize>,
    ) -> Pressed {
        let mut now = self.expect(&at)?;
        // 続けて送るとまとめて読まれ、動かないことがあるので、1つずつ確かめる。
        while now != position {
            let (arrow, next): (&[u8], _) = if now < position {
                (b"\x1b[B", now + 1)
            } else {
                (b"\x1b[A", now - 1)
            };
            self.press(arrow)?;
            self.expect(|rows, menu| (at(rows, menu) == Some(next)).then_some(()))?;
            now = next;
        }
        Ok(())
    }

    fn kiro_question(&mut self, question: &Question, selection: &Selection) -> Pressed {
        let own = question.options.len();
        // 自由記述の行には番号がなく、印がそこにある時は選択肢の外と読める。
        let at = |rows: &[String], menu: &Menu| {
            (kiro_asks(rows) && shows_question(rows, menu, question))
                .then(|| menu.cursor.unwrap_or(own))
        };
        let text = selection
            .text
            .as_deref()
            .filter(|text| !text.trim().is_empty());
        match (text, &selection.option_indexes[..]) {
            (Some(text), _) => {
                self.move_to(own, at)?;
                self.paste(text, false)?;
                self.wait_for(|seen| is_typed(seen, text))?;
                // 番号で始まる文章は選択肢と読めてしまうので、印のある行に書けたことを見る。
                let start: String = squeeze(text).chars().take(8).collect();
                self.enter_while(|seen| {
                    kiro_asks(&seen.rows)
                        && squeeze(&seen.rows.concat()).contains(&squeeze(&question.text))
                        && seen.rows.iter().any(|row| {
                            let row = squeeze(row);
                            row.strip_prefix('❯').is_some_and(|row| {
                                row.starts_with("[Pastedtext")
                                    || !row.is_empty()
                                        && (row.starts_with(&start) || start.starts_with(row))
                            })
                        })
                })
            }
            (None, [index]) if (*index as usize) < own => {
                self.move_to(*index as usize, at)?;
                self.press(b"\r")
            }
            _ => self.give_up(),
        }
    }

    /// Codex の自由記述は、選択肢に添えるメモとして書く。
    fn codex_question(&mut self, question: &Question, selection: &Selection) -> Pressed {
        let menu =
            self.expect(|rows, menu| shows_question(rows, menu, question).then(|| menu.clone()))?;
        let chosen = match selection.option_indexes[..] {
            [index] => Some(index as usize),
            [] => menu.position(|label| dialog::codex_label(label) == "None of the above"),
            _ => None,
        };
        let Some(chosen) = chosen.filter(|index| *index < menu.choices.len()) else {
            return self.give_up();
        };
        let Some(text) = selection
            .text
            .as_deref()
            .filter(|text| !text.trim().is_empty())
        else {
            return self.digit(chosen);
        };
        let from = menu.cursor.unwrap_or(0);
        let arrow: &[u8] = if from < chosen { b"\x1b[B" } else { b"\x1b[A" };
        for _ in 0..from.abs_diff(chosen) {
            self.press(arrow)?;
        }
        self.expect(|_, menu| (menu.cursor == Some(chosen)).then_some(()))?;
        self.press(b"\t")?;
        self.wait_for(|seen| squeeze(&seen.rows.concat()).contains("esctoclearnotes"))?;
        self.paste(text, false)?;
        self.wait_for(|seen| is_typed(seen, text))?;
        self.enter()
    }

    fn wait_for(&mut self, wanted: impl Fn(&Snapshot) -> bool) -> Pressed {
        if self.comes(SCREEN_WITHIN, wanted) {
            Ok(())
        } else {
            self.give_up()
        }
    }

    fn comes(&self, within: Duration, wanted: impl Fn(&Snapshot) -> bool) -> bool {
        let until = Instant::now() + within;
        while !self.console.look().is_some_and(|seen| wanted(&seen)) {
            if Instant::now() >= until {
                return false;
            }
            thread::sleep(LOOK_EVERY);
        }
        true
    }

    fn plan(&mut self, cli: Cli, item: &Item, approve: bool, feedback: Option<&str>) -> Pressed {
        let menu = self.shown(cli, item)?;
        if approve {
            return match approve_plan(cli, &menu) {
                Some(position) => self.digit(position),
                None => self.give_up(),
            };
        }
        let Some(feedback) = feedback.filter(|text| !text.trim().is_empty()) else {
            return self.press(b"\x1b");
        };
        match menu.position(|label| label.starts_with("Tell Claude what to change")) {
            Some(position) => {
                self.digit(position)?;
                self.expect(|_, menu| (menu.cursor == Some(position)).then_some(()))?;
                self.fill(position, feedback)
            }
            None => self.give_up(),
        }
    }

    /// `known` は、入力欄が出ていると分かっている時に true。
    fn text(&mut self, text: &str, known: bool) -> Pressed {
        let Some(seen) = self.console.look() else {
            return self.give_up();
        };
        // 選択肢が出ている時に文章を送ると、別の質問に答えてしまう。
        if text.trim().is_empty() || is_asking(&seen.rows) {
            return self.give_up();
        }
        self.paste(text, true)?;
        // CLI が忙しいと本文と Enter がまとまって届き、送信にならない。
        let already = times_typed(&seen, text);
        let typed = self.wait_for(|seen| times_typed(seen, text) > already);
        // 文字の入らない画面で Enter だけが効くと、選ばれている許可を認めてしまう。
        let is_free = |seen: &Snapshot| {
            !is_asking(&seen.rows)
                || !kiro_asks(&seen.rows)
                    && times_typed(seen, text) > already
                    && is_own_list(&seen.rows, text)
        };
        if known {
            return self.enter_while(is_free);
        }
        typed?;
        let Some(written) = self.console.look() else {
            return self.give_up();
        };
        self.enter_while(is_free)?;
        self.wait_for(|now| !is_same_screen(&now.rows, &written.rows))
    }

    fn key(&mut self, item: &Item, key: TerminalKey, screen: &[String]) -> Pressed {
        let Some(seen) = self.console.look() else {
            return self.give_up();
        };
        match &item.body {
            // 利用者が見た画面と違うなら、見ていないものを決めてしまう。
            Some(Body::Screen { .. }) if !is_same_screen(screen, &seen.rows) => {
                return self.give_up();
            }
            Some(Body::Screen { .. }) => {}
            _ if Menu::read(&seen.rows).is_none() => return self.give_up(),
            _ => {}
        }
        self.write(inject::key(key, seen.modes), false)?;
        let moved = |now: &Snapshot| !is_same_screen(&now.rows, &seen.rows);
        match key {
            TerminalKey::Enter | TerminalKey::Escape => self.wait_for(moved),
            _ => {
                // 端まで来ていれば、押しても動かない。
                self.comes(STAYS_FOR, moved);
                Ok(())
            }
        }
    }

    fn shown(&mut self, cli: Cli, item: &Item) -> Pressed<Menu> {
        let rivals = self.rivals;
        self.expect(|rows, menu| {
            let is_other = rivals.iter().any(|other| {
                other.detail != item.detail && is_shown(cli, other, rows) && !covers(item, other)
                    || other.detail == item.detail
                        && other.body != item.body
                        && is_shown(cli, other, rows)
            });
            (!is_other && is_shown(cli, item, rows)).then(|| menu.clone())
        })
    }

    fn fill(&mut self, position: usize, text: &str) -> Pressed {
        self.paste(text, false)?;
        // 選択肢の行に出るのは、書いた文の1行目だけ。
        let first = first_line(text).unwrap_or_default();
        let start: String = squeeze(first).chars().take(8).collect();
        self.expect(|_, menu| {
            squeeze(&menu.choices.get(position)?.label)
                .contains(&start)
                .then_some(())
        })?;
        self.enter()
    }

    fn paste(&mut self, text: &str, keep_draft: bool) -> Pressed {
        let Some(seen) = self.console.look() else {
            return self.give_up();
        };
        match inject::text(text, false, seen.modes) {
            Ok(steps) => self.write(steps, keep_draft),
            Err(inject::CannotPaste) => self.give_up(),
        }
    }

    fn enter(&mut self) -> Pressed {
        self.write(inject::enter(), false)
    }

    /// 本文との間を空けた後、押す直前の画面を見てから Enter を送る。
    fn enter_while(&mut self, wanted: impl Fn(&Snapshot) -> bool) -> Pressed {
        thread::sleep(inject::BEFORE_ENTER);
        if !self.console.look().is_some_and(|seen| wanted(&seen)) {
            return self.give_up();
        }
        self.press(b"\r")
    }

    fn digit(&mut self, position: usize) -> Pressed {
        // 10番目からは、1文字目が別の選択肢を選んでしまう。
        if position >= 9 {
            return self.give_up();
        }
        self.press((position + 1).to_string().as_bytes())
    }

    fn press(&mut self, bytes: &[u8]) -> Pressed {
        self.write(
            vec![Step {
                wait: Duration::ZERO,
                bytes: bytes.to_vec(),
            }],
            false,
        )
    }

    fn write(&mut self, steps: Vec<Step>, keep_draft: bool) -> Pressed {
        match self.console.write(steps, keep_draft) {
            Reply::Written => {
                self.started = true;
                Ok(())
            }
            Reply::Refused {
                reason: Refusal::DraftInTerminal,
            } if !self.started => Err(DeliveryOutcome::DraftInTerminal),
            Reply::Refused { .. } => self.give_up(),
            _ => Err(DeliveryOutcome::Unconfirmed),
        }
    }

    /// 期待する選択肢が画面に出るまで待つ。
    fn expect<T>(&mut self, wanted: impl Fn(&[String], &Menu) -> Option<T>) -> Pressed<T> {
        let until = Instant::now() + SCREEN_WITHIN;
        loop {
            let found = self
                .console
                .look()
                .and_then(|seen| Menu::read(&seen.rows).and_then(|menu| wanted(&seen.rows, &menu)));
            if let Some(found) = found {
                return Ok(found);
            }
            if Instant::now() >= until {
                return self.give_up();
            }
            thread::sleep(LOOK_EVERY);
        }
    }

    fn give_up<T>(&self) -> Pressed<T> {
        Err(if self.started {
            DeliveryOutcome::Unconfirmed
        } else {
            DeliveryOutcome::NotWritten
        })
    }
}

fn shows_question(rows: &[String], menu: &Menu, question: &Question) -> bool {
    let same = |shown: &str, label: &str| {
        let (shown, label) = (squeeze(shown), squeeze(label));
        !shown.is_empty() && (label.starts_with(&shown) || shown.starts_with(&label))
    };
    menu.choices.len() >= question.options.len()
        && question
            .options
            .iter()
            .zip(&menu.choices)
            .all(|(option, choice)| same(&choice.label, &option.label))
        && squeeze(
            &dialog::antigravity_question(rows)
                .unwrap_or_else(|| region(rows))
                .concat(),
        )
        .contains(&squeeze(&question.text))
}

/// Antigravity の自由入力の欄。
fn after_answer_mark(rows: &[String]) -> Option<&[String]> {
    let rows = dialog::antigravity_question(rows)?;
    let at = rows.iter().rposition(|row| row.trim() == "Your answer:")?;
    Some(&rows[at + 1..])
}

fn submit(menu: &Menu) -> Option<usize> {
    menu.position(|label| label == "Submit answers")
}

/// 今回だけの許可。以後も許す選択肢とは、文言が完全に一致するかで分ける。
fn approve_once(cli: Cli, menu: &Menu) -> Option<usize> {
    match cli {
        Cli::Claude => menu.position(|label| label == "Yes"),
        Cli::Codex => menu.position(dialog::is_codex_yes),
        Cli::Antigravity => menu.position(dialog::is_antigravity_yes),
        Cli::Kiro => menu.position(|label| label == "Allow once"),
    }
}

/// 計画だけを認め、その後の編集は1つずつ確かめる。
fn approve_plan(cli: Cli, menu: &Menu) -> Option<usize> {
    match cli {
        Cli::Claude => menu.position(|label| label == "Yes, manually approve edits"),
        Cli::Antigravity | Cli::Codex | Cli::Kiro => None,
    }
}

/// 一部だけが見えている時に、別のコマンドと取り違えないために要る長さ。
const ENOUGH: usize = 24;

/// 画面の承認が、この内容のものか。
fn shows_approval(rows: &[String], tool: &str, command: &str) -> bool {
    let shown = region(rows);
    if tool != "Bash" && command.starts_with('{') {
        let name = tool.rsplit("__").next().unwrap_or(tool);
        return squeeze(&shown.concat()).contains(&squeeze(name));
    }
    if tool != "Bash" && command.starts_with('/') {
        return shows_file(shown, command);
    }
    let (whole, command) = (pack(&shown.concat()), pack(command));
    if whole.contains(&command) {
        return true;
    }
    // 長いコマンドは、終わりが省かれるか、始まりが画面の上へ流れて見えない。
    let is_cut = whole.match_indices('…').any(|(at, _)| {
        (0..at)
            .filter(|from| whole.is_char_boundary(*from))
            .map(|from| &whole[from..at])
            .take_while(|part| part.chars().count() >= ENOUGH)
            .any(|part| command.starts_with(part))
    });
    let has_scrolled = shown.len() == rows.len() && {
        let head: String = whole.chars().take(ENOUGH).collect();
        head.chars().count() == ENOUGH
            && command
                .match_indices(&head)
                .any(|(at, _)| whole.starts_with(&command[at..]))
    };
    is_cut || has_scrolled
}

/// 画面には、作業フォルダーからの短いパスやファイル名だけが出る。
fn shows_file(rows: &[String], path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ends_with_name = |word: &str| {
        word.strip_suffix(name)
            .is_some_and(|head| head.is_empty() || head.ends_with('/'))
    };
    let mut paths = rows
        .iter()
        .flat_map(|row| row.split_whitespace())
        .map(|word| word.trim_matches(['"', '\'', '`', '(', ')', '?', ':', ',']))
        .filter(|word| word.contains('/') && ends_with_name(word))
        .map(|word| word.trim_start_matches(['.', '~', '…']))
        .peekable();
    if paths.peek().is_some() {
        return paths.any(|shown| path.ends_with(shown.trim_start_matches("/../")));
    }
    squeeze(&rows.concat()).contains(&squeeze(name))
}

fn pack(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '│')
        .collect()
}

/// 画面から読んだ承認が、Hook で全文の分かっている承認と同じか。画面では終わりが省かれる。
pub fn is_same_approval(cli: Cli, full: &ItemDetail, seen: &ItemDetail) -> bool {
    let (
        ItemDetail::Approval { command, tool },
        ItemDetail::Approval {
            command: shown,
            tool: used,
        },
    ) = (full, seen)
    else {
        return false;
    };
    // Kiro の画面では省かれない。同じファイルでも、読むのと書くのは別の承認。
    if cli == Cli::Kiro {
        return tool == used && pack(command) == pack(shown);
    }
    let (command, shown) = (pack(command), pack(shown));
    let shown = shown.trim_end_matches('…');
    command == shown || (shown.chars().count() >= ENOUGH && command.starts_with(shown))
}

/// 対象の名前だけでは分からない変更の中身が、見せたものと同じか。
fn is_same_sight(one: Option<&Body>, other: Option<&Body>) -> bool {
    match (one, other) {
        (Some(Body::Screen { rows }), Some(Body::Screen { rows: now })) => {
            is_same_screen(rows, now)
        }
        _ => true,
    }
}

/// `item` のコマンドが `other` を丸ごと含み、画面の両方に当てはまって見えるだけか。
fn covers(item: &Item, other: &Item) -> bool {
    let command = |item: &Item| match &item.detail {
        ItemDetail::Approval { tool, command } if tool == "Bash" => Some(pack(command)),
        _ => None,
    };
    command(item)
        .zip(command(other))
        .is_some_and(|(item, other)| item != other && item.contains(&other))
}

fn is_typed(seen: &Snapshot, text: &str) -> bool {
    times_typed(seen, text) > 0
}

/// 選択肢に見えるものが、自分で書いた番号つきの文章そのものか。
fn is_own_list(rows: &[String], text: &str) -> bool {
    let lines: Vec<String> = text.lines().map(squeeze).collect();
    Menu::read(rows).is_some_and(|menu| {
        menu.choices.iter().all(|choice| {
            let label = squeeze(&choice.label);
            !label.is_empty() && lines.iter().any(|line| line.contains(&label))
        })
    })
}

/// 書いた文の終わりが、画面にいくつ見えるか。
fn times_typed(seen: &Snapshot, text: &str) -> usize {
    let screen = squeeze(&seen.rows.concat());
    let text: Vec<char> = squeeze(text).chars().collect();
    let end: String = text[text.len().saturating_sub(8)..].iter().collect();
    screen.matches(&end).count() + screen.matches("[Pastedtext").count()
}
