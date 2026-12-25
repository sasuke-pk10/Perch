//! Mac での開発用。画面の下端にタスクバーがあるものとして扱う。

use super::{Anchor, Rect, Window};

const TASKBAR: i32 = 48;
const TRAY: i32 = 220;

pub fn anchor_in(monitor: Rect, scale: f64) -> Anchor {
    let scaled = |size: i32| (f64::from(size) * scale) as i32;
    Anchor {
        monitor,
        taskbar: Rect {
            top: monitor.bottom - scaled(TASKBAR),
            ..monitor
        },
        right: monitor.right - scaled(TRAY),
        room: Some(monitor.width() / 2),
        dark: false,
        covered: false,
    }
}

pub fn front_window() -> Option<Window> {
    None
}

pub fn raise(_window: Window) -> bool {
    false
}

pub fn give_way() {}

pub fn find_window(_word: &str) -> Option<Window> {
    None
}

pub fn reopen_after_update() {}

pub fn package_family() -> Option<String> {
    None
}
