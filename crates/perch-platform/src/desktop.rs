//! タスクバー、ほかの窓、重ねて表示する窓の扱い。Windows 以外では開発用の簡単な代役を使う。

use serde::{Deserialize, Serialize};

#[cfg(windows)]
#[path = "desktop/windows.rs"]
mod system;
#[cfg(not(windows))]
#[path = "desktop/other.rs"]
mod system;

pub use system::*;

/// 画面の左上を原点とする、実際の画素での位置。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(self) -> i32 {
        self.right - self.left
    }

    pub fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }
}

/// 帯を置く場所。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Anchor {
    pub monitor: Rect,
    /// 画面の下端にあるタスクバーの、見えている部分。上や左右にある時は、浮かべる合図として、
    /// 下端の高さ0の矩形にする。
    pub taskbar: Rect,
    /// 帯の右端。時計や通知領域の左隣になる。
    pub right: i32,
    /// `right` から、隣にあるアプリのアイコンまでの幅。読み取れなければ None。
    pub room: Option<i32>,
    pub dark: bool,
    /// 全画面の動画やゲームが前にある間は、帯も隠す。
    pub covered: bool,
}

/// 利用者が作業していた窓。使い回された番号と取り違えないよう、プロセスも覚える。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub handle: isize,
    pub process: u32,
}
