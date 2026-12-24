//! このセッションの未処理の正本。つながった相手には、最初に全体、以後は変化を配る。

use std::{
    collections::HashSet,
    path::Path,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use perch_proto::{
    AgentMessage, Body, Cli, DeliveryOutcome, Item, ItemDetail, PROTOCOL_VERSION, Session,
    SessionActivity,
};

use crate::{
    dialog::Dialog,
    drive,
    signal::{self, Ask, Signal},
};

/// 端末で答えたことが Peek の利用者にも伝わるよう、すぐには消さない。
const SHOW_RESOLVED: Duration = Duration::from_secs(4);
/// 描き直しの一瞬だけ消えた選択肢を、答えたものと間違えない。
const GONE_FOR: Duration = Duration::from_millis(1500);

struct Tracked {
    item: Item,
    key: Option<String>,
    /// CLI は待っておらず、答えを次の指示として送る質問か。
    left: bool,
    added_at: Instant,
    /// Perch からの返答を書き込んでいる最中か。
    replying: bool,
    settled: bool,
    /// 手伝いのエージェントが求めたものか。
    by_helper: bool,
    seen: bool,
    missing_since: Option<Instant>,
    remove_at: Option<Instant>,
}

impl Tracked {
    /// 画面に出ている手伝いの承認は、メインの入力や完了とは関わりなく、画面から消えるまで残る。
    fn outlives_turn(&self) -> bool {
        self.by_helper && self.seen
    }
}

struct State {
    session: Option<Session>,
    /// `claude mcp` のような、会話にならない使い方では現さない。
    visible: bool,
    items: Vec<Tracked>,
    listeners: Vec<Sender<AgentMessage>>,
    /// 画面に出れば質問になる、Hook からの予告。
    expected: Vec<Ask>,
    /// 答えを待たずに出された質問。CLI の手が空いたら積む。
    left: Vec<Ask>,
    /// 描きかけを読まないよう、続けて2度同じものを見てから積む。
    glimpsed: Option<Dialog>,
    /// 動いている手伝いのエージェント。
    helpers: HashSet<String>,
    /// まだ鳴っていないタイマー。鳴ると、仕掛けたエージェントが自分で続きを始める。
    timers: HashSet<String>,
    /// メインは答え終え、手伝いが終わるのを待っている。
    paused: bool,
    prompts: u64,
    created: u64,
    /// 届いた知らせの数。
    heard: u64,
}

#[derive(Clone)]
pub struct Tracker {
    id: String,
    shared: Arc<(Mutex<State>, Condvar)>,
}

impl Tracker {
    /// 知らないコマンドを包んだ時は `cli` が None で、Perch には現れない。
    /// `visible` が false なら、最初の Hook が届くまで Perch に現れない。
    pub fn new(id: &str, cli: Option<Cli>, cwd: &Path, visible: bool) -> Self {
        let session = cli.map(|cli| Session {
            id: id.to_owned(),
            cli,
            project: cwd
                .file_name()
                .unwrap_or(cwd.as_os_str())
                .to_string_lossy()
                .into_owned(),
            cwd: shorten_home(cwd),
            activity: SessionActivity::Idle,
        });
        Self {
            id: id.to_owned(),
            shared: Arc::new((
                Mutex::new(State {
                    session,
                    visible,
                    items: Vec::new(),
                    listeners: Vec::new(),
                    expected: Vec::new(),
                    left: Vec::new(),
                    glimpsed: None,
                    helpers: HashSet::new(),
                    timers: HashSet::new(),
                    paused: false,
                    prompts: 0,
                    created: 0,
                    heard: 0,
                }),
                Condvar::new(),
            )),
        }
    }

    pub fn attach(&self) -> (AgentMessage, Receiver<AgentMessage>) {
        let (sender, receiver) = mpsc::channel();
        let mut state = self.lock();
        state.listeners.push(sender);
        let snapshot = AgentMessage::Snapshot {
            protocol: PROTOCOL_VERSION,
            sessions: state
                .session
                .iter()
                .filter(|_| state.visible)
                .cloned()
                .collect(),
            items: state.items.iter().map(|kept| kept.item.clone()).collect(),
        };
        (snapshot, receiver)
    }

    pub fn cli(&self) -> Option<Cli> {
        self.lock().session.as_ref().map(|session| session.cli)
    }

    pub fn submitted(&self) {
        let mut state = self.lock();
        state.tell(&AgentMessage::Submitted {
            session_id: self.id.clone(),
        });
        state.stop_waiting();
    }

    /// 新しく積んだ項目の ID を返す。
    pub fn apply(&self, signal: Signal) -> Option<String> {
        self.change(&mut self.lock(), signal)
    }

    /// 手を止めたまま、手伝いもタイマーも残っていなければ、メインの完了とみなす。
    pub fn finish_paused(&self, before: u64) -> Option<String> {
        let mut state = self.lock();
        let is_over = state.paused
            && state.helpers.is_empty()
            && state.timers.is_empty()
            && state.heard == before;
        let message = String::new();
        is_over
            .then(|| self.change(&mut state, Signal::Finished { message }))
            .flatten()
    }

    pub fn is_paused(&self) -> bool {
        self.lock().paused
    }

    fn change(&self, state: &mut State, signal: Signal) -> Option<String> {
        state.show();
        // 手伝いとタイマーの動きは、メインの知らせとして数えない。
        match &signal {
            Signal::HelperStarted { id } => {
                state.helpers.insert(id.clone());
                return None;
            }
            Signal::HelperStopped { id } => {
                state.helpers.remove(id);
                return None;
            }
            Signal::TimerSet { key } => {
                state.timers.insert(key.clone());
                return None;
            }
            Signal::TimerEnded { key } => {
                state.timers.remove(key);
                return None;
            }
            _ => {}
        }
        state.paused = signal == Signal::Paused;
        let mut added = None;
        state.heard += 1;
        match signal {
            Signal::Started => {
                state.helpers.clear();
                state.timers.clear();
                state.expected.clear();
                state.left.clear();
                state.settle(|_| true);
                state.set_activity(SessionActivity::Idle);
            }
            Signal::Prompted => {
                state.expected.clear();
                state.left.clear();
                state.prompts += 1;
                state.settle(|kept| !kept.outlives_turn());
                state.work_on();
            }
            Signal::Reported => {
                // ほかの手伝いが、まだ承認を待っていることがある。
                state.settle(|kept| !is_dialog(&kept.item));
                state.work_on();
            }
            Signal::Asked(ask) => {
                let Ask {
                    key,
                    detail,
                    summary,
                    body,
                    by_helper,
                    ..
                } = ask;
                let item = state.item(&self.id, detail, named(by_helper, summary), body);
                added = Some(state.keep(item, Some(key), by_helper));
                state.set_activity(SessionActivity::Waiting);
            }
            Signal::MayAsk(ask) => state.expected.push(ask),
            Signal::Left(ask) => state.left.push(ask),
            Signal::ToolRan { key } => {
                state.expected.retain(|ask| ask.key != key);
                let mut first = true;
                state.settle(|kept| kept.key.as_ref() == Some(&key) && std::mem::take(&mut first));
                state.stop_waiting();
            }
            Signal::Finished { message } => {
                state.expected.clear();
                state.settle(|kept| !kept.outlives_turn());
                let left = std::mem::take(&mut state.left);
                if left.is_empty() {
                    added =
                        Some(state.add_result(&self.id, ItemDetail::Done, message, "完了しました"));
                    state.set_activity(SessionActivity::Idle);
                } else {
                    added = Some(state.add_left(&self.id, left, message));
                    state.set_activity(SessionActivity::Waiting);
                }
            }
            Signal::Failed { message } => {
                state.settle(|_| true);
                added = Some(state.add_result(
                    &self.id,
                    ItemDetail::Error,
                    message,
                    "エラーで止まりました",
                ));
                state.set_activity(SessionActivity::Failed);
            }
            // 積むのは、画面を写し取った `call` に任せる。
            Signal::Waits { .. } => {}
            Signal::Resumed => state.stop_waiting(),
            Signal::Paused
            | Signal::HelperStarted { .. }
            | Signal::HelperStopped { .. }
            | Signal::TimerSet { .. }
            | Signal::TimerEnded { .. } => {}
            Signal::Interrupted => {
                state.settle(|kept| is_dialog(&kept.item));
                state.set_activity(SessionActivity::Idle);
            }
        }
        self.shared.1.notify_all();
        added
    }

    pub fn set_body(&self, item_id: &str, body: Body) {
        let mut state = self.lock();
        let Some(kept) = state.find(item_id) else {
            return;
        };
        kept.item.body = Some(body);
        let item = kept.item.clone();
        state.tell(&AgentMessage::ItemChanged { item });
    }

    /// 入力待ちの項目に付けた画面の写しを、いまの画面に合わせる。
    pub fn refresh(&self, rows: &[String]) {
        let mut state = self.lock();
        let mut changed = Vec::new();
        for kept in &mut state.items {
            if kept.item.detail == ItemDetail::Waiting
                && !kept.settled
                && let Some(Body::Screen { rows: shown }) = &mut kept.item.body
                && shown != rows
            {
                *shown = rows.to_vec();
                changed.push(kept.item.clone());
            }
        }
        for item in changed {
            state.tell(&AgentMessage::ItemChanged { item });
        }
    }

    /// 同じ時に答えを待っている、ほかの項目。
    pub fn others(&self, item_id: &str) -> Vec<Item> {
        let state = self.lock();
        let others = state
            .items
            .iter()
            .filter(|kept| !kept.settled && kept.item.id != item_id);
        others.map(|kept| kept.item.clone()).collect()
    }

    /// Hook から予告があり、まだ画面で見つかっていない承認があるか。
    pub fn expects(&self) -> bool {
        !self.lock().expected.is_empty()
    }

    pub fn dismiss(&self, item_id: &str) {
        self.lock().remove(|kept| kept.item.id == item_id);
    }

    /// 返答を始める。もう答えの要らない項目なら None。
    pub fn begin_reply(&self, item_id: &str) -> Option<Item> {
        let mut state = self.lock();
        let kept = state
            .find(item_id)
            .filter(|kept| !kept.settled && !kept.replying && kept.item.replyable)?;
        kept.replying = true;
        Some(kept.item.clone())
    }

    pub fn is_left(&self, item_id: &str) -> bool {
        self.lock().find(item_id).is_some_and(|kept| kept.left)
    }

    pub fn refuse_reply(&self, item_id: &str, reply_id: String) {
        self.lock().tell(&AgentMessage::Delivery {
            reply_id,
            item_id: item_id.to_owned(),
            outcome: DeliveryOutcome::NotWritten,
        });
    }

    pub fn finish_reply(
        &self,
        item_id: &str,
        reply_id: String,
        outcome: DeliveryOutcome,
        done: bool,
    ) {
        let mut state = self.lock();
        state.tell(&AgentMessage::Delivery {
            reply_id,
            item_id: item_id.to_owned(),
            outcome,
        });
        if done && outcome == DeliveryOutcome::Delivered {
            state.remove(|kept| kept.item.id == item_id);
            state.resume();
        } else if let Some(kept) = state.find(item_id) {
            kept.replying = false;
            if std::mem::take(&mut kept.settled) {
                state.settle(|kept| kept.item.id == item_id);
            }
        }
    }

    pub fn prompts(&self) -> u64 {
        self.lock().prompts
    }

    /// CLI が次の入力を受け取るまで待つ。
    pub fn wait_for_prompt(&self, after: u64, within: Duration) -> bool {
        let (state, timeout) = self
            .shared
            .1
            .wait_timeout_while(self.lock(), within, |state| state.prompts <= after)
            .unwrap_or_else(PoisonError::into_inner);
        drop(state);
        !timeout.timed_out()
    }

    pub fn is_settled(&self, item_id: &str) -> bool {
        self.lock().find(item_id).is_none_or(|kept| kept.settled)
    }

    /// 画面を見る必要のある項目ができるまで待つ。
    pub fn wait_until_needed(&self) {
        let idle = |state: &mut State| !state.needs_screen();
        drop(self.shared.1.wait_while(self.lock(), idle));
    }

    pub fn is_needed(&self) -> bool {
        self.lock().needs_screen()
    }

    pub fn heard(&self) -> u64 {
        self.lock().heard
    }

    /// `before` の後に何の知らせも届かなければ、まだ利用者を待っているものとして積む。
    pub fn call(&self, before: u64, summary: &str, rows: Vec<String>) {
        let mut state = self.lock();
        if state.heard != before {
            return;
        }
        for kept in state.items.iter().filter(|kept| !kept.settled) {
            match &kept.item.body {
                // 前の待ちに答えたと分からないまま次の待ちに入ったら、新しく知らせ直す。
                Some(Body::Screen { rows: shown })
                    if kept.item.detail == ItemDetail::Waiting
                        && !kept.replying
                        && !(is_same_screen(shown, &rows) && kept.fresh()) => {}
                _ => return,
            }
        }
        state.remove(|kept| !kept.settled);
        state.show();
        state.add(
            &self.id,
            ItemDetail::Waiting,
            signal::first_line(summary)
                .unwrap_or("入力を待っているようです")
                .to_owned(),
            Some(Body::Screen { rows }),
            None,
        );
        state.set_activity(SessionActivity::Waiting);
        self.shared.1.notify_all();
    }

    /// 画面だけで分かったダイアログを、まだなければ積む。
    pub fn show_dialog(&self, dialog: Option<Dialog>, is_shown: impl Fn(&Item) -> bool) {
        let mut state = self.lock();
        let known = state
            .items
            .iter()
            .any(|kept| is_dialog(&kept.item) && !kept.settled && is_shown(&kept.item));
        let again = dialog.is_some() && state.glimpsed == dialog;
        state.glimpsed.clone_from(&dialog);
        let Some(dialog) = dialog.filter(|_| again && !known) else {
            return;
        };
        let Some(cli) = state.session.as_ref().map(|session| session.cli) else {
            return;
        };
        let same: Vec<usize> = (0..state.expected.len())
            .filter(|at| {
                let ask = &state.expected[*at];
                // Kiro は、手伝いが何を求めているのかを画面に出さない。
                dialog.by_helper && cli == Cli::Kiro
                    || drive::is_same_approval(cli, &ask.detail, &dialog.detail)
            })
            .collect();
        // 同じ対象の予告が重なると、どちらの中身か分からないので、画面の写しを見せる。
        let is_unclear = dialog.body.is_some() && same.len() > 1;
        let expected = same
            .first()
            .filter(|_| !is_unclear)
            .map(|at| state.expected.remove(*at));
        // 画面では長いコマンドが省かれるので、全文は Hook のものを使う。
        let mut summary = dialog.summary;
        let mut by_helper = dialog.by_helper;
        let (detail, body, key) = match expected {
            Some(ask) => {
                // 画面の幅で折り返された見出しは、途中で切れている。
                by_helper |= ask.by_helper;
                if ask.summary.starts_with(&summary) || dialog.by_helper {
                    summary = ask.summary;
                }
                (ask.detail, ask.body, Some(ask.key))
            }
            None => (dialog.detail, dialog.body, None),
        };
        state.show();
        // 手伝いの承認は、メインの画面の番号や Enter では答えられない。
        let item = state.item(&self.id, detail, named(by_helper, summary), body);
        state.keep(
            Item {
                replyable: !dialog.by_helper,
                ..item
            },
            key,
            by_helper,
        );
        state.set_activity(SessionActivity::Waiting);
        self.shared.1.notify_all();
    }

    /// 画面から消えた選択肢を、端末で答えたものとして片付ける。
    pub fn look(&self, now: Instant, is_shown: impl Fn(&Item) -> bool) {
        let mut state = self.lock();
        let mut gone = Vec::new();
        for kept in &mut state.items {
            if kept.settled || !is_dialog(&kept.item) {
                continue;
            }
            if is_shown(&kept.item) {
                kept.seen = true;
                kept.missing_since = None;
            } else if kept.seen
                && now.duration_since(*kept.missing_since.get_or_insert(now)) >= GONE_FOR
            {
                gone.push(kept.item.id.clone());
            }
        }
        if !gone.is_empty() {
            state.settle(|kept| gone.contains(&kept.item.id));
            state.resume();
        }
        state.remove(|kept| kept.remove_at.is_some_and(|at| at <= now));
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Tracked {
    /// 1つの待ちに、Hook と音の両方が届くことがある間か。
    fn fresh(&self) -> bool {
        self.added_at.elapsed() < Duration::from_secs(3)
    }
}

impl State {
    fn needs_screen(&self) -> bool {
        self.items.iter().any(|kept| {
            kept.remove_at.is_some()
                || (!kept.settled
                    && (is_dialog(&kept.item) || kept.item.detail == ItemDetail::Waiting))
        })
    }

    fn tell(&mut self, message: &AgentMessage) {
        self.listeners
            .retain(|listener| listener.send(message.clone()).is_ok());
    }

    fn show(&mut self) {
        if !std::mem::replace(&mut self.visible, true)
            && let Some(session) = self.session.clone()
        {
            self.tell(&AgentMessage::SessionChanged { session });
        }
    }

    fn find(&mut self, item_id: &str) -> Option<&mut Tracked> {
        self.items.iter_mut().find(|kept| kept.item.id == item_id)
    }

    fn add(
        &mut self,
        session_id: &str,
        detail: ItemDetail,
        summary: String,
        body: Option<Body>,
        key: Option<String>,
    ) -> String {
        let item = self.item(session_id, detail, summary, body);
        self.keep(item, key, false)
    }

    fn item(
        &mut self,
        session_id: &str,
        detail: ItemDetail,
        summary: String,
        body: Option<Body>,
    ) -> Item {
        self.created += 1;
        Item {
            id: format!("{session_id}-{}", self.created),
            session_id: session_id.to_owned(),
            created_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_millis() as u64),
            summary,
            body,
            replyable: true,
            resolved_in_terminal: None,
            detail,
        }
    }

    fn keep(&mut self, item: Item, key: Option<String>, by_helper: bool) -> String {
        let id = item.id.clone();
        self.tell(&AgentMessage::ItemChanged { item: item.clone() });
        self.items.push(Tracked {
            item,
            key,
            left: false,
            added_at: Instant::now(),
            replying: false,
            settled: false,
            by_helper,
            seen: false,
            missing_since: None,
            remove_at: None,
        });
        id
    }

    fn add_result(
        &mut self,
        session_id: &str,
        detail: ItemDetail,
        message: String,
        otherwise: &str,
    ) -> String {
        let summary = signal::first_line(&message).unwrap_or(otherwise).to_owned();
        self.add(session_id, detail, summary, signal::markdown(message), None)
    }

    /// 1つの指示でまとめて答えるので、1つの項目にする。
    fn add_left(&mut self, session_id: &str, left: Vec<Ask>, message: String) -> String {
        let summary = left[0].summary.clone();
        let questions = left
            .into_iter()
            .flat_map(|ask| match ask.detail {
                ItemDetail::Question { questions } => questions,
                _ => Vec::new(),
            })
            .collect();
        let detail = ItemDetail::Question { questions };
        let id = self.add(session_id, detail, summary, signal::markdown(message), None);
        if let Some(kept) = self.find(&id) {
            kept.left = true;
        }
        id
    }

    fn work_on(&mut self) {
        let is_waiting = self
            .items
            .iter()
            .any(|kept| !kept.settled && is_dialog(&kept.item));
        self.set_activity(if is_waiting {
            SessionActivity::Waiting
        } else {
            SessionActivity::Working
        });
    }

    /// 答えが要らなくなった項目を片付ける。返答の書き込み中なら、その結果に任せる。
    fn settle(&mut self, mut which: impl FnMut(&Tracked) -> bool) {
        let mut resolved = Vec::new();
        let mut finished = Vec::new();
        for kept in &mut self.items {
            if kept.settled || !which(kept) {
                continue;
            }
            kept.settled = true;
            if kept.replying {
                continue;
            }
            if is_dialog(&kept.item) {
                kept.item.resolved_in_terminal = Some(true);
                kept.remove_at = Some(Instant::now() + SHOW_RESOLVED);
                resolved.push(kept.item.clone());
            } else {
                finished.push(kept.item.id.clone());
            }
        }
        for item in resolved {
            self.tell(&AgentMessage::ItemChanged { item });
        }
        self.remove(|kept| finished.contains(&kept.item.id));
    }

    fn remove(&mut self, which: impl Fn(&Tracked) -> bool) {
        let (gone, kept) = std::mem::take(&mut self.items)
            .into_iter()
            .partition::<Vec<_>, _>(which);
        self.items = kept;
        for kept in gone {
            self.tell(&AgentMessage::ItemRemoved {
                item_id: kept.item.id,
            });
        }
    }

    /// 推定で出した入力待ちを片付ける。
    fn stop_waiting(&mut self) {
        self.settle(|kept| kept.item.detail == ItemDetail::Waiting);
        self.resume();
    }

    /// 答えた後、ほかに待たせているものがなければ動いている状態へ戻す。
    fn resume(&mut self) {
        let waiting = self
            .items
            .iter()
            .any(|kept| !kept.settled && is_dialog(&kept.item));
        let was_waiting = self
            .session
            .as_ref()
            .is_some_and(|session| session.activity == SessionActivity::Waiting);
        if was_waiting && !waiting {
            self.set_activity(SessionActivity::Working);
        }
    }

    fn set_activity(&mut self, activity: SessionActivity) {
        let Some(session) = &mut self.session else {
            return;
        };
        if session.activity != activity {
            session.activity = activity;
            let session = session.clone();
            self.tell(&AgentMessage::SessionChanged { session });
        }
    }
}

/// 経過時間や待ちの印だけが動く画面を、変わったとみなさない。
/// `build-1` と `build-2` のような違いは見逃さない。
pub fn is_same_screen(one: &[String], other: &[String]) -> bool {
    let still = |rows: &[String]| {
        rows.iter()
            .flat_map(|row| row.split_whitespace())
            .filter(|word| !is_time(word) && !word.chars().all(is_spinner))
            .collect::<Vec<_>>()
            .join(" ")
    };
    still(one) == still(other)
}

fn is_spinner(c: char) -> bool {
    ('\u{2800}'..='\u{28ff}').contains(&c)
}

/// `12s` や `1m05s`、`1:23` の形。
fn is_time(word: &str) -> bool {
    let word = word.trim_matches(['(', ')', ',', '·', '•']);
    word.starts_with(|c: char| c.is_ascii_digit())
        && word.ends_with(|c: char| c.is_ascii_digit() || c == 's')
        && word.contains(['s', ':'])
        && word
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, 'h' | 'm' | 's' | ':' | '.'))
}

fn named(by_helper: bool, summary: String) -> String {
    if by_helper {
        format!("サブエージェント：{summary}")
    } else {
        summary
    }
}

fn is_dialog(item: &Item) -> bool {
    matches!(
        item.detail,
        ItemDetail::Question { .. } | ItemDetail::Approval { .. } | ItemDetail::Plan
    )
}

fn shorten_home(path: &Path) -> String {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    match home.and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker() -> Tracker {
        Tracker::new("s", Some(Cli::Claude), Path::new("/work/perch"), true)
    }

    fn ask(key: &str) -> Signal {
        Signal::Asked(Ask {
            by_helper: false,
            key: key.into(),
            detail: ItemDetail::Plan,
            summary: key.into(),
            body: None,
            transcript: None,
        })
    }

    /// つなぎ直した相手に見える項目と、答え終わったかどうか。
    fn seen(tracker: &Tracker) -> Vec<(String, bool)> {
        match tracker.attach().0 {
            AgentMessage::Snapshot { items, .. } => items
                .into_iter()
                .map(|item| (item.summary, item.resolved_in_terminal == Some(true)))
                .collect(),
            other => panic!("{other:?}"),
        }
    }

    fn activity(tracker: &Tracker) -> SessionActivity {
        tracker.lock().session.as_ref().unwrap().activity
    }

    #[test]
    fn 同じ承認が2つ並んだら_動いた分だけ片付ける() {
        let tracker = tracker();
        tracker.apply(ask("a"));
        tracker.apply(ask("a"));
        tracker.apply(Signal::ToolRan { key: "a".into() });
        assert_eq!(seen(&tracker), [("a".into(), true), ("a".into(), false)]);
        assert_eq!(activity(&tracker), SessionActivity::Waiting);
        tracker.apply(Signal::ToolRan { key: "a".into() });
        assert_eq!(activity(&tracker), SessionActivity::Working);
    }

    #[test]
    fn ほかの手伝いの結果が届いても_承認待ちは残す() {
        let tracker = tracker();
        tracker.apply(ask("a"));
        tracker.apply(Signal::Reported);
        assert_eq!(seen(&tracker), [("a".into(), false)]);
        assert_eq!(activity(&tracker), SessionActivity::Waiting);
        tracker.apply(Signal::ToolRan { key: "a".into() });
        tracker.apply(Signal::Reported);
        assert_eq!(activity(&tracker), SessionActivity::Working);
    }

    #[test]
    fn 画面に出た手伝いの承認だけが_メインの入力や完了の後も残る() {
        let tracker = Tracker::new("s", Some(Cli::Codex), Path::new("/work"), true);
        let detail = ItemDetail::Approval {
            tool: "Bash".into(),
            command: "npm install".into(),
        };
        let asked = |by_helper| {
            Signal::MayAsk(Ask {
                by_helper,
                key: "a".into(),
                detail: detail.clone(),
                summary: "入れる".into(),
                body: None,
                transcript: None,
            })
        };
        let show = || {
            for _ in 0..2 {
                let dialog = Dialog {
                    detail: detail.clone(),
                    summary: "入れる".into(),
                    body: None,
                    by_helper: false,
                };
                tracker.show_dialog(Some(dialog), |_| true);
            }
            tracker.look(Instant::now(), |_| true);
        };
        let done = || Signal::Finished {
            message: "済".into(),
        };
        // 自動で断られ、画面に出なかった。
        tracker.apply(asked(true));
        tracker.apply(done());
        tracker.apply(Signal::Prompted);
        assert!(!tracker.expects());
        tracker.apply(asked(false));
        show();
        assert_eq!(seen(&tracker), [("入れる".into(), false)]);

        tracker.apply(Signal::Started);
        tracker.apply(asked(true));
        show();
        tracker.apply(done());
        assert!(seen(&tracker).contains(&("サブエージェント：入れる".into(), false)));
    }

    #[test]
    fn 経過時間だけの違いは同じ画面で_番号の違いは別の画面() {
        let same = |one: &str, other: &str| is_same_screen(&[one.into()], &[other.into()]);
        assert!(same("⠋ 待っています (9s)", "⠙ 待っています (1m02s)"));
        assert!(!same("rm -rf build-1", "rm -rf build-2"));
        assert!(!same("kill 123", "kill 456"));
        assert!(!same("chmod 644 a", "chmod 777 a"));
    }

    #[test]
    fn 完了は次の入力で消える() {
        let tracker = tracker();
        tracker.apply(Signal::Finished {
            message: "# 直しました\n詳細".into(),
        });
        assert_eq!(seen(&tracker), [("直しました".into(), false)]);
        tracker.apply(Signal::Prompted);
        assert_eq!(seen(&tracker), []);
    }

    #[test]
    fn 画面から選択肢が消え続けたら端末で答えたとみなす() {
        let tracker = tracker();
        tracker.apply(ask("a"));
        let start = Instant::now();
        tracker.look(start, |_| false);
        tracker.look(start + GONE_FOR * 2, |_| false);
        assert_eq!(seen(&tracker), [("a".into(), false)], "まだ描かれていない");
        tracker.look(start, |_| true);
        tracker.look(start, |_| false);
        tracker.look(start + GONE_FOR / 2, |_| false);
        assert_eq!(seen(&tracker), [("a".into(), false)], "描き直しの途中");
        tracker.look(start + GONE_FOR, |_| false);
        assert_eq!(seen(&tracker), [("a".into(), true)]);
        tracker.look(start + Duration::from_secs(60), |_| false);
        assert_eq!(seen(&tracker), []);
    }

    #[test]
    fn 書き込めなかった返答の間に端末で答えたら_回答済みになる() {
        let tracker = tracker();
        let id = tracker.apply(ask("a")).unwrap();
        assert!(tracker.begin_reply(&id).is_some());
        assert!(tracker.begin_reply(&id).is_none(), "二重の返答");
        tracker.apply(Signal::ToolRan { key: "a".into() });
        assert_eq!(seen(&tracker), [("a".into(), false)]);
        tracker.finish_reply(&id, "r".into(), DeliveryOutcome::NotWritten, true);
        assert_eq!(seen(&tracker), [("a".into(), true)]);
    }
}
