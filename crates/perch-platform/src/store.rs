//! Microsoft Store からの更新。取得と導入は Windows の Store に任せる。Store から入れていなければ使えない。

#[cfg(windows)]
#[path = "store/windows.rs"]
mod system;
#[cfg(not(windows))]
#[path = "store/other.rs"]
mod system;

pub use system::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// 頼んだことを終えた。入れる時は、ふつうはこれを受け取る前に、アプリが閉じられる。
    Completed,
    Canceled,
    Failed(String),
}
