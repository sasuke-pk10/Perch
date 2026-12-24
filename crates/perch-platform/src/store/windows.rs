//! Windows.Services.Store による実装。

use std::ffi::c_void;

use windows::{
    Services::Store::{
        StoreContext, StorePackageUpdate, StorePackageUpdateResult, StorePackageUpdateState,
        StorePackageUpdateStatus,
    },
    Win32::{Foundation::HWND, UI::Shell::IInitializeWithWindow},
    core::{Interface, Result as WindowsResult},
};
use windows_collections::IIterable;
use windows_future::IAsyncOperationWithProgress;

use super::Outcome;
use crate::desktop::package_family;

type Operation = IAsyncOperationWithProgress<StorePackageUpdateResult, StorePackageUpdateStatus>;

/// 版の番号は持たない。Store が教えるのは、いま入っている版の番号とみられる。
#[derive(Clone)]
pub struct Update(Vec<StorePackageUpdate>);

/// Store の確認の画面を出している途中。
pub struct Asking(Operation);

pub fn is_available() -> bool {
    package_family().is_some()
}

/// 新しい版を探す。Windows は30分に1回、1日に10回までしか実際には問い合わせず、それ以上は前の結果を返す。
pub fn find() -> Result<Option<Update>, String> {
    look().map_err(|error| error.to_string())
}

fn look() -> WindowsResult<Option<Update>> {
    let updates = StoreContext::GetDefault()?
        .GetAppAndOptionalStorePackageUpdatesAsync()?
        .join()?;
    let packages: Vec<StorePackageUpdate> = updates.into_iter().collect();
    Ok((!packages.is_empty()).then_some(Update(packages)))
}

impl Update {
    fn packages(&self) -> IIterable<StorePackageUpdate> {
        let packages: Vec<_> = self.0.iter().cloned().map(Some).collect();
        packages.into()
    }

    /// Store の自動更新が切られている時と、従量制の回線では、断りなく入れることはできない。
    pub fn can_be_silent(&self) -> bool {
        StoreContext::GetDefault()
            .and_then(|store| store.CanSilentlyDownloadStorePackageUpdates())
            .unwrap_or(false)
    }

    pub fn download(&self) -> Outcome {
        finish(
            StoreContext::GetDefault().and_then(|store| {
                store.TrySilentDownloadStorePackageUpdatesAsync(&self.packages())
            }),
        )
    }

    /// 入れる時に、このアプリは閉じられる。
    pub fn install(&self) -> Outcome {
        finish(StoreContext::GetDefault().and_then(|store| {
            store.TrySilentDownloadAndInstallStorePackageUpdatesAsync(&self.packages())
        }))
    }

    /// Store の確認の画面を `owner` の窓に出す。窓を作ったスレッドで呼ぶ。
    pub fn ask(&self, owner: isize) -> Result<Asking, String> {
        let ask = || {
            let store = StoreContext::GetDefault()?;
            let window: IInitializeWithWindow = store.cast()?;
            unsafe { window.Initialize(HWND(owner as *mut c_void)) }?;
            store.RequestDownloadAndInstallStorePackageUpdatesAsync(&self.packages())
        };
        ask()
            .map(Asking)
            .map_err(|error: windows::core::Error| error.to_string())
    }
}

impl Asking {
    /// 返事を待つ間は戻らないので、窓を作ったスレッドでは呼ばない。
    pub fn wait(self) -> Outcome {
        finish(Ok(self.0))
    }
}

fn finish(operation: WindowsResult<Operation>) -> Outcome {
    let state = operation
        .and_then(|operation| operation.join())
        .and_then(|result| result.OverallState());
    match state {
        Ok(StorePackageUpdateState::Completed) => Outcome::Completed,
        Ok(StorePackageUpdateState::Canceled) => Outcome::Canceled,
        Ok(StorePackageUpdateState::ErrorLowBattery) => {
            Outcome::Failed("電池の残りが少ないため、入れられませんでした".into())
        }
        Ok(
            StorePackageUpdateState::ErrorWiFiRecommended
            | StorePackageUpdateState::ErrorWiFiRequired,
        ) => Outcome::Failed("Wi-Fi につないでから、もう一度試してください".into()),
        Ok(_) => Outcome::Failed("Store で更新できませんでした".into()),
        Err(error) => Outcome::Failed(error.to_string()),
    }
}
