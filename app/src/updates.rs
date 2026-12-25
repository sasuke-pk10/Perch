//! 新しい版を探して知らせ、利用者が選んだ時に入れる。取得と導入は Microsoft Store が行う。

use std::{
    fs,
    path::PathBuf,
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use perch_platform::store::{self, Outcome, Update};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Wry, menu::MenuItem};

use crate::{overlay, settings};

const LOOK_EVERY: Duration = Duration::from_secs(60);
/// 起動した直後など、ネットワークにつながっていなかった時に、もう一度確かめるまでの時間。
const RETRY_AFTER: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    NotChecked,
    /// Store から入れたものではないので、更新できない。
    NotFromStore,
    Checking,
    Latest,
    /// `problem` は、入れようとしてできなかった理由。
    Found {
        problem: Option<String>,
    },
    Installing,
    /// 次に起動した時から新しい版になる。
    Installed,
    Failed {
        reason: String,
    },
}

/// 設定の画面に見せるもの。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    current: &'static str,
    /// 最後に確かめ終えた時刻。UNIX 時刻（ミリ秒）。
    checked_at: Option<u64>,
    #[serde(flatten)]
    status: Status,
}

struct State {
    status: Status,
    checked_at: Option<SystemTime>,
    found: Option<Update>,
    /// 見つけた版を取り終えているか。
    fetched: bool,
    /// 取ろうとして、できなかった時刻。
    failed_at: Option<SystemTime>,
    /// 見つけたことを帯で知らせたか。
    told: bool,
}

pub struct Updates {
    state: Mutex<State>,
    /// 取得と導入を、同時に Store へ頼まない。
    turn: Mutex<()>,
    /// 最後に確かめた時刻。起動し直しても、間隔を守る。
    record: PathBuf,
}

impl Updates {
    pub fn new(record: PathBuf) -> Self {
        let checked_at = fs::read_to_string(&record)
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds));
        let status = if store::is_available() {
            Status::NotChecked
        } else {
            Status::NotFromStore
        };
        Self {
            state: Mutex::new(State {
                status,
                checked_at,
                found: None,
                fetched: false,
                failed_at: None,
                told: false,
            }),
            turn: Mutex::new(()),
            record,
        }
    }

    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn is_found(&self) -> bool {
        self.with(|state| matches!(state.status, Status::Found { .. }))
    }

    pub fn report(&self) -> Report {
        self.with(|state| Report {
            current: env!("CARGO_PKG_VERSION"),
            checked_at: state
                .checked_at
                .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                .map(|past| past.as_millis() as u64),
            status: state.status.clone(),
        })
    }

    fn show(&self, app: &AppHandle, status: Status) {
        // 帯の知らせは消えるので、メニューにも残す。
        if let Some(item) = app.try_state::<MenuItem<Wry>>() {
            let _ = item.set_text(match status {
                Status::Found { .. } => "更新して再起動",
                _ => "更新を確認",
            });
        }
        self.with(|state| state.status = status);
        let _ = app.emit("updates", self.report());
    }

    /// 終わるまで戻らない。
    pub fn check(&self, app: &AppHandle) {
        let begins = self.with(|state| {
            let busy = matches!(
                state.status,
                Status::NotFromStore | Status::Checking | Status::Installing
            );
            if !busy {
                state.status = Status::Checking;
            }
            !busy
        });
        if !begins {
            return;
        }
        self.show(app, Status::Checking);
        let found = store::find();
        let now = SystemTime::now();
        let status = self.with(|state| {
            state.checked_at = Some(now);
            match found {
                Ok(update) => {
                    state.found = update;
                    state.fetched = false;
                }
                // 前に見つけた版は、確かめ直せなくても入れられる。
                Err(_) if state.found.is_some() => {}
                Err(reason) => return Status::Failed { reason },
            }
            match state.found {
                Some(_) => Status::Found { problem: None },
                None => Status::Latest,
            }
        });
        // 見つけた版を入れる前に終了したら、次に起動した時にもう一度探す。
        if matches!(status, Status::Latest)
            && let Ok(past) = now.duration_since(UNIX_EPOCH)
        {
            let _ = fs::write(&self.record, past.as_secs().to_string());
        }
        self.show(app, status);
    }

    /// 見つけてある版を先に取っておき、帯で知らせる。アプリが閉じることはしない。
    fn prepare(&self, app: &AppHandle) {
        let update = self.with(|state| {
            let rested = is_due(state.failed_at, RETRY_AFTER, SystemTime::now());
            state.found.clone().filter(|_| rested && !state.fetched)
        });
        if let Some(update) = update.filter(|update| self.is_found() && update.can_be_silent()) {
            let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
            let fetched = update.download() == Outcome::Completed;
            self.with(|state| {
                state.fetched = fetched;
                state.failed_at = (!fetched).then(SystemTime::now);
            });
        }
        // 一覧を開いている時、全画面の時、鳥がいない時は見えないので、見えるようになるまで待つ。
        if self.is_found()
            && app.state::<overlay::Overlay>().can_say()
            && !self.with(|state| std::mem::replace(&mut state.told, true))
        {
            overlay::say(app, "更新があります");
        }
    }

    /// 利用者が押した時に入れる。アプリは閉じられ、Windows が開き直す。終わるまで戻らない。
    pub fn install(&self, app: &AppHandle, owner: &tauri::WebviewWindow) {
        let Some(update) = self.with(|state| {
            let found = matches!(state.status, Status::Found { .. });
            let update = state.found.clone().filter(|_| found)?;
            state.status = Status::Installing;
            Some(update)
        }) else {
            return;
        };
        self.show(app, Status::Installing);
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        // Store の設定や回線の都合で断りなく入れられない時は、Store の確認の画面を出す。
        let outcome = if update.can_be_silent() {
            update.install()
        } else {
            ask(app, owner, update).map_or_else(Outcome::Failed, store::Asking::wait)
        };
        let status = match outcome {
            Outcome::Completed => Status::Installed,
            Outcome::Canceled => Status::Found { problem: None },
            Outcome::Failed(reason) => Status::Found {
                problem: Some(reason),
            },
        };
        self.show(app, status);
    }
}

/// Store の画面は、窓を作ったスレッドからしか出せない。
fn ask(
    app: &AppHandle,
    owner: &tauri::WebviewWindow,
    update: Update,
) -> Result<store::Asking, String> {
    #[cfg(windows)]
    let owner = owner.hwnd().map_err(|error| error.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let owner = {
        let _ = owner;
        0
    };
    let (answer, asked) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = answer.send(update.ask(owner));
    })
    .map_err(|error| error.to_string())?;
    asked.recv().map_err(|error| error.to_string())?
}

fn is_due(checked_at: Option<SystemTime>, every: Duration, now: SystemTime) -> bool {
    // 時計が戻されて未来の記録になっていたら、待ち続けないように確かめ直す。
    checked_at.is_none_or(|at| now.duration_since(at).map_or(true, |past| past >= every))
}

pub fn follow(app: &AppHandle) {
    if !store::is_available() {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(LOOK_EVERY);
            let settings = app.state::<settings::Store>().get();
            if !settings.auto_check {
                continue;
            }
            let updates = app.state::<Updates>();
            let (checked_at, failed) = updates.with(|state| {
                let failed = matches!(state.status, Status::Failed { .. });
                (state.checked_at, failed)
            });
            let every = if failed {
                RETRY_AFTER
            } else {
                settings.check_every.period()
            };
            if is_due(checked_at, every, SystemTime::now()) {
                updates.check(&app);
                updates.with(|state| state.told = false);
            }
            updates.prepare(&app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::CheckEvery;

    #[test]
    fn 選んだ間隔が過ぎた時と_まだ一度も確かめていない時に確かめる() {
        let hours = |count: u64| Duration::from_secs(count * 60 * 60);
        let now = UNIX_EPOCH + hours(24 * 365);
        for (every, count) in [
            (CheckEvery::SixHours, 6),
            (CheckEvery::Day, 24),
            (CheckEvery::Week, 168),
        ] {
            assert!(is_due(Some(now - hours(count)), every.period(), now));
            assert!(!is_due(Some(now - hours(count - 1)), every.period(), now));
        }
        assert!(is_due(None, CheckEvery::Week.period(), now));
        assert!(is_due(Some(now + hours(1)), CheckEvery::Day.period(), now));
    }
}
