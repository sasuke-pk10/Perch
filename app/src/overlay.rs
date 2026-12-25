//! 画面全体に重ねる透明な窓。見えている形だけを残すので、ほかの窓の邪魔をしない。

use std::sync::{Mutex, PoisonError};

use perch_platform::desktop::{self, Anchor, Rect, Window};
use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const LABEL: &str = "overlay";

/// 帯のほかに開いているもの。
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Opened {
    List,
    Peek,
}

#[derive(Default)]
struct State {
    anchor: Option<Anchor>,
    /// 窓の左上を原点とする、見えている部分。
    parts: Vec<Rect>,
    open: Option<Opened>,
    /// 入力を受け取っているか。
    focused: bool,
    /// 入力を受け取る前に作業していた窓。
    before: Option<Window>,
}

#[cfg(windows)]
impl State {
    /// 画面でのこの位置に、見えている部分があるか。
    fn contains(&self, (x, y): (i32, i32)) -> bool {
        let (left, top) = self
            .anchor
            .map_or((0, 0), |anchor| (anchor.monitor.left, anchor.monitor.top));
        self.parts
            .iter()
            .any(|part| part.contains(x - left, y - top))
    }
}

#[derive(Default)]
pub struct Overlay(Mutex<State>);

pub fn build(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("overlay.html".into()))
        .title("Perchlet")
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .focused(false)
        .visible(false)
        .build()
}

/// 帯を少しの間伸ばして、ひとこと知らせる。
pub fn say(app: &AppHandle, words: &str) {
    let _ = app.emit_to(LABEL, "say", words);
}

/// メニューから、帯を引っ込めるか呼び戻す。どちらになるかは、帯の側が決めて `tucked` で返す。
pub fn toggle_tuck(app: &AppHandle) {
    let _ = app.emit_to(LABEL, "tuck", ());
}

impl Overlay {
    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn anchor(&self) -> Option<Anchor> {
        self.with(|state| state.anchor)
    }

    /// 画面で描いている部分か、開いているものが変わった。
    pub fn shape(&self, window: &WebviewWindow, parts: Vec<Rect>, open: Option<Opened>) {
        apply_shape(window, &parts);
        self.with(|state| (state.parts, state.open) = (parts, open));
    }

    /// 帯が見えていて、ひとこと知らせられるか。鳥がいない間は、見えている部分がない。
    pub fn can_say(&self) -> bool {
        self.with(|state| {
            state.open.is_none()
                && !state.parts.is_empty()
                && state.anchor.is_some_and(|anchor| !anchor.covered)
        })
    }

    /// 前から入力していたら true。
    pub fn take_focus(&self, window: &WebviewWindow) -> bool {
        let front = desktop::front_window();
        let held = self.with(|state| {
            state.before = front.or(state.before);
            std::mem::replace(&mut state.focused, true) && front.is_none()
        });
        accept_focus(window, true);
        let _ = window.set_focus();
        held
    }

    /// 別の窓を開くので、作業していた窓へは戻さない。
    pub fn forget_focus(&self) {
        self.with(|state| state.before = None);
    }

    /// 入力を終えたら、作業していた窓へ戻す。
    pub fn return_focus(&self, window: &WebviewWindow) {
        let before = self.with(|state| {
            std::mem::take(&mut state.focused)
                .then(|| state.before.take())
                .flatten()
        });
        accept_focus(window, false);
        // 利用者が自分で別の窓へ移っていれば、引き戻さない。
        if let Some(before) = before
            && desktop::front_window().is_none()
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

/// 鳥が飛び立って見えなくなるまでの時間。Band.svelte の動きは、この間に終わる。
#[cfg(windows)]
const TAKE_OFF: std::time::Duration = std::time::Duration::from_millis(260);

/// 作業しているモニターのタスクバーに合わせて窓を置き直し、最前面を保つ。
#[cfg(windows)]
pub fn follow(app: &AppHandle) {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    use crate::{
        roost::{Roost, Step},
        settings::Store,
    };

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

    let (handle, mut roost, mut last) = (app.clone(), Roost::default(), None);
    desktop::watch(move || {
        let overlay = handle.state::<Overlay>();
        let mut anchors: Vec<Anchor> = desktop::main_anchor().into_iter().collect();
        if handle.state::<Store>().get().follow_screen {
            anchors.extend(desktop::other_anchors());
        }
        // 一覧は閉じてからついて行く。計画は、読みながら別のモニターで作業できるように残す。
        let busy = overlay.with(|state| {
            state.open == Some(Opened::Peek)
                || desktop::cursor().is_some_and(|cursor| state.contains(cursor))
        });
        let step = roost.step(&anchors, desktop::working_monitor(), busy, Instant::now());
        let flying = matches!(step, Step::Fly(_));
        let anchor = match step {
            Step::Stay(anchor) => anchor,
            Step::Fly(anchor) => {
                let _ = handle.emit_to(LABEL, "leave", ());
                thread::sleep(TAKE_OFF);
                Some(anchor)
            }
        };
        if let Some(anchor) = anchor {
            // 倍率の違うモニターへ移した時は、大きさを合わせ直すのにもう一度要る。
            for _ in 0..2 {
                if !system.is_at(anchor.monitor) {
                    system.place(anchor.monitor);
                }
            }
        }
        if flying || anchor != last {
            last = anchor;
            overlay.with(|state| state.anchor = anchor);
            let _ = handle.emit_to(LABEL, "anchor", anchor);
        }
        system.keep_on_top();
    });

    let handle = app.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(80));
            // 閉じている間も読み、古い押下を次に持ち越さない。
            let Some(at) = desktop::clicked() else {
                continue;
            };
            if handle
                .state::<Overlay>()
                .with(|state| state.open.is_some() && !state.contains(at))
            {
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
            let inside = app
                .state::<Overlay>()
                .with(|state| state.parts.iter().any(|part| part.contains(x, y)));
            if through != Some(!inside) {
                through = Some(!inside);
                let _ = window.set_ignore_cursor_events(!inside);
            }
        }
    });
}
