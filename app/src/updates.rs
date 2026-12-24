//! 新しい版をいつ探し、いつ入れるかを決める。取得と導入は Microsoft Store が行う。

use std::{
    fs,
    path::PathBuf,
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use perch_platform::{
    hub::Hub,
    store::{self, Outcome, Update},
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{overlay, settings};

/// 開き直してもらうには、起動から60秒以上動いている必要がある。最初に見るまでの時間も兼ねる。
const LOOK_EVERY: Duration = Duration::from_secs(61);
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
    Found {
        version: String,
    },
    Installing {
        version: String,
    },
    /// 次に起動した時から新しい版になる。
    Installed {
        version: String,
    },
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
    /// 断りなく入れられず、利用者に任せた版。同じ版を何度も知らせない。
    left_to_user: Option<String>,
    /// 質問や完了が溜まっているか。
    waiting: bool,
}

pub struct Updates {
    state: Mutex<State>,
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
                left_to_user: None,
                waiting: false,
            }),
            record,
        }
    }

    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn note(&self, hub: &Hub) {
        let waiting = !hub.is_empty();
        self.with(|state| state.waiting = waiting);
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
        self.with(|state| state.status = status);
        let _ = app.emit("updates", self.report());
    }

    /// 終わるまで戻らない。
    pub fn check(&self, app: &AppHandle) {
        let begins = self.with(|state| {
            let busy = matches!(
                state.status,
                Status::NotFromStore | Status::Checking | Status::Installing { .. }
            );
            if !busy {
                state.status = Status::Checking;
            }
            !busy
        });
        if !begins {
            return;
        }
        let _ = app.emit("updates", self.report());
        let found = store::find();
        let now = SystemTime::now();
        let status = match &found {
            Ok(Some(update)) => Status::Found {
                version: update.version.clone(),
            },
            Ok(None) => Status::Latest,
            Err(reason) => Status::Failed {
                reason: reason.clone(),
            },
        };
        self.with(|state| {
            state.checked_at = Some(now);
            state.found = found.unwrap_or_default();
        });
        // 見つけた版を入れる前に終了したら、次に起動した時にもう一度探す。
        if matches!(status, Status::Latest)
            && let Ok(past) = now.duration_since(UNIX_EPOCH)
        {
            let _ = fs::write(&self.record, past.as_secs().to_string());
        }
        self.show(app, status);
    }

    /// 見つけてある版を、作業の邪魔をせずに入れる。
    fn install_quietly(&self, app: &AppHandle) {
        let Some(update) = self.with(|state| {
            state.found.clone().filter(|update| {
                matches!(&state.status, Status::Found { .. })
                    && state.left_to_user.as_ref() != Some(&update.version)
            })
        }) else {
            return;
        };
        if !update.can_be_silent() {
            self.leave_to_user(app, &update);
            return;
        }
        if !self.is_quiet(app) {
            return;
        }
        if update.download() != Outcome::Completed {
            self.leave_to_user(app, &update);
            return;
        }
        // 取り終えるまでの間に、質問が届いているかもしれない。
        if !self.is_quiet(app) {
            return;
        }
        let version = update.version.clone();
        self.show(
            app,
            Status::Installing {
                version: version.clone(),
            },
        );
        match update.install() {
            Outcome::Completed => self.show(app, Status::Installed { version }),
            Outcome::Canceled | Outcome::Failed(_) => {
                self.show(app, Status::Found { version });
                self.leave_to_user(app, &update);
            }
        }
    }

    fn leave_to_user(&self, app: &AppHandle, update: &Update) {
        self.with(|state| state.left_to_user = Some(update.version.clone()));
        overlay::say(app, "更新があります");
    }

    /// 答えを待っているものがなく、利用者が帯も設定も開いていないか。
    fn is_quiet(&self, app: &AppHandle) -> bool {
        !self.with(|state| state.waiting)
            && !app.state::<overlay::Overlays>().is_any_open()
            && app.get_webview_window(crate::SETTINGS).is_none()
    }

    /// 利用者が押した時に、Store の確認の画面を出して入れる。終わるまで戻らない。
    pub fn install_now(&self, app: &AppHandle, owner: &tauri::WebviewWindow) -> Result<(), String> {
        let update = self
            .with(|state| state.found.clone())
            .ok_or("更新が見つかりません")?;
        let version = update.version.clone();
        self.show(
            app,
            Status::Installing {
                version: version.clone(),
            },
        );
        let asking = ask(app, owner, update);
        match asking.map(store::Asking::wait) {
            Ok(Outcome::Completed) => self.show(app, Status::Installed { version }),
            Ok(Outcome::Canceled) => self.show(app, Status::Found { version }),
            Ok(Outcome::Failed(reason)) | Err(reason) => {
                self.show(app, Status::Found { version });
                return Err(reason);
            }
        }
        Ok(())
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
            if !settings.auto_update {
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
            }
            updates.install_quietly(&app);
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
