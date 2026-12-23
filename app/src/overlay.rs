//! 画面全体に重ねる透明な窓。見えている形だけを残すので、ほかの窓の邪魔をしない。

use std::sync::{Mutex, PoisonError};

use perch_platform::desktop::{self, Anchor, Rect, Window};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

pub const LABEL: &str = "overlay";

#[derive(Default)]
struct State {
    anchor: Option<Anchor>,
    /// 窓の左上を原点とする、見えている部分。
    parts: Vec<Rect>,
    open: bool,
    /// 入力欄を使う前に作業していた窓。
    before: Option<Window>,
    focused: bool,
}

#[derive(Default)]
pub struct Overlay(Mutex<State>);

impl Overlay {
    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn anchor(&self) -> Option<Anchor> {
        self.with(|state| state.anchor)
    }

    /// 画面で描いている部分が変わった。`open` は、一覧か Peek が開いているか。
    pub fn shape(&self, window: &WebviewWindow, parts: Vec<Rect>, open: bool) {
        apply_shape(window, &parts);
        self.with(|state| (state.parts, state.open) = (parts, open));
    }

    pub fn take_focus(&self, window: &WebviewWindow) {
        let front = desktop::front_window();
        self.with(|state| {
            state.focused = true;
            state.before = front.or(state.before);
        });
        accept_focus(window, true);
        let _ = window.set_focus();
    }

    /// 入力を終えたら、作業していた窓へ戻す。
    pub fn return_focus(&self, window: &WebviewWindow) {
        let (focused, before) =
            self.with(|state| (std::mem::take(&mut state.focused), state.before.take()));
        accept_focus(window, false);
        // 利用者が自分で別の窓へ移っていれば、引き戻さない。
        if focused
            && desktop::front_window().is_none()
            && let Some(before) = before
        {
            desktop::raise(before);
        }
    }
}

#[cfg(windows)]
fn system(window: &WebviewWindow) -> Option<desktop::Overlay> {
    let handle = window.hwnd().ok()?;
    Some(desktop::Overlay::new(handle.0 as isize))
}

#[cfg(windows)]
fn apply_shape(window: &WebviewWindow, parts: &[Rect]) {
    if let Some(system) = system(window) {
        system.shape(parts);
    }
}

#[cfg(windows)]
fn accept_focus(window: &WebviewWindow, accept: bool) {
    if let Some(system) = system(window) {
        system.accept_focus(accept);
    }
}

#[cfg(not(windows))]
fn apply_shape(_window: &WebviewWindow, _parts: &[Rect]) {}

#[cfg(not(windows))]
fn accept_focus(_window: &WebviewWindow, _accept: bool) {}

/// タスクバーの変化に合わせて窓を置き直し、最前面を保つ。
#[cfg(windows)]
pub fn follow(app: &AppHandle) {
    use std::{thread, time::Duration};

    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let Some(system) = system(&window) else {
        return;
    };
    system.accept_focus(false);
    system.shape(&[]);
    let _ = window.show();
    // 表示する時に、窓の種類が作り直されることがある。
    system.accept_focus(false);
    let (handle, mut last) = (app.clone(), None);
    desktop::watch(move || {
        let anchor = desktop::anchor();
        if anchor != last {
            last = anchor;
            handle
                .state::<Overlay>()
                .with(|state| state.anchor = anchor);
            if let Some(anchor) = anchor {
                system.place(anchor.monitor);
            }
            let _ = handle.emit_to(LABEL, "anchor", anchor);
        }
        system.keep_on_top();
    });

    let handle = app.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(80));
            let overlay = handle.state::<Overlay>();
            let (open, parts, anchor) =
                overlay.with(|state| (state.open, state.parts.clone(), state.anchor));
            let origin = anchor.map_or((0, 0), |anchor| (anchor.monitor.left, anchor.monitor.top));
            let parts: Vec<Rect> = parts
                .iter()
                .map(|part| Rect {
                    left: part.left + origin.0,
                    top: part.top + origin.1,
                    right: part.right + origin.0,
                    bottom: part.bottom + origin.1,
                })
                .collect();
            // 閉じている間も読み、古い押下を次に持ち越さない。
            if desktop::clicked_outside(&parts) && open {
                let _ = handle.emit_to(LABEL, "clicked-outside", ());
            }
        }
    });
}

/// 開発用。カーソルが見えている部分の上にある時だけ、クリックを受け取る。
#[cfg(not(windows))]
pub fn follow(app: &AppHandle) {
    use std::{thread, time::Duration};

    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let Ok(Some(monitor)) = window.primary_monitor() else {
        return;
    };
    let area = monitor.work_area();
    let rect = Rect {
        left: area.position.x,
        top: area.position.y,
        right: area.position.x + area.size.width as i32,
        bottom: area.position.y + area.size.height as i32,
    };
    let _ = window.set_position(area.position);
    let _ = window.set_size(area.size);
    let _ = window.show();
    let anchor = desktop::anchor_in(rect, monitor.scale_factor());
    app.state::<Overlay>()
        .with(|state| state.anchor = Some(anchor));
    let _ = app.emit_to(LABEL, "anchor", Some(anchor));
    let app = app.clone();
    thread::spawn(move || {
        let mut through = None;
        loop {
            thread::sleep(Duration::from_millis(50));
            let Ok(cursor) = window.cursor_position() else {
                continue;
            };
            let (x, y) = (cursor.x as i32 - rect.left, cursor.y as i32 - rect.top);
            let overlay = app.state::<Overlay>();
            let inside = overlay.with(|state| state.parts.iter().any(|part| part.contains(x, y)));
            if through != Some(!inside) {
                through = Some(!inside);
                let _ = window.set_ignore_cursor_events(!inside);
            }
        }
    });
}
