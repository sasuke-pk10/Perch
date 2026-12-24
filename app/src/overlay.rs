//! 画面全体に重ねる透明な窓。見えている形だけを残すので、ほかの窓の邪魔をしない。

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use perch_platform::desktop::{self, Anchor, Rect, Window};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// メインのモニターの窓。ほかのモニターの窓は `overlay-1` から続く。
pub const MAIN: &str = "overlay";

#[derive(Default)]
struct State {
    anchor: Option<Anchor>,
    /// 窓の左上を原点とする、見えている部分。
    parts: Vec<Rect>,
    open: bool,
}

/// 入力の受け取り先は、窓をいくつ重ねていても1つしかない。
#[derive(Default)]
struct Focus {
    /// 入力を受け取っている帯の、窓の名前。
    holder: Option<String>,
    /// 入力を受け取る前に作業していた窓。
    before: Option<Window>,
}

#[cfg(windows)]
impl State {
    /// 画面でのこの位置に、見えている部分があるか。
    fn contains(&self, x: i32, y: i32) -> bool {
        let (left, top) = self
            .anchor
            .map_or((0, 0), |anchor| (anchor.monitor.left, anchor.monitor.top));
        self.parts
            .iter()
            .any(|part| part.contains(x - left, y - top))
    }
}

#[derive(Default)]
pub struct Overlays {
    /// モニターごとの窓の状態。窓の名前で引く。
    states: Mutex<HashMap<String, State>>,
    focus: Mutex<Focus>,
}

pub fn build(app: &AppHandle, label: &str) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App("overlay.html".into()))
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

/// メインの帯を少しの間伸ばして、ひとこと知らせる。
pub fn say(app: &AppHandle, words: &str) {
    let _ = app.emit_to(MAIN, "say", words);
}

impl Overlays {
    fn all<T>(&self, change: impl FnOnce(&mut HashMap<String, State>) -> T) -> T {
        change(&mut self.states.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn with<T>(&self, label: &str, change: impl FnOnce(&mut State) -> T) -> T {
        self.all(|all| change(all.entry(label.to_owned()).or_default()))
    }

    pub fn anchor(&self, window: &WebviewWindow) -> Option<Anchor> {
        self.with(window.label(), |state| state.anchor)
    }

    /// 画面で描いている部分が変わった。`open` は、一覧か Peek が開いているか。
    pub fn shape(&self, window: &WebviewWindow, parts: Vec<Rect>, open: bool) {
        apply_shape(window, &parts);
        self.with(window.label(), |state| {
            (state.parts, state.open) = (parts, open)
        });
    }

    fn focus<T>(&self, change: impl FnOnce(&mut Focus) -> T) -> T {
        change(&mut self.focus.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// メインの帯が見えていて、ひとこと知らせられるか。
    pub fn can_say(&self) -> bool {
        self.with(MAIN, |state| {
            !state.open && state.anchor.is_some_and(|anchor| !anchor.covered)
        })
    }

    /// 前からこの窓で入力していたら true。
    pub fn take_focus(&self, window: &WebviewWindow) -> bool {
        let front = desktop::front_window();
        let held = self.focus(|focus| {
            let last = focus.holder.replace(window.label().to_owned());
            let held = front.is_none() && last.as_deref() == Some(window.label());
            focus.before = front.or(focus.before);
            held
        });
        accept_focus(window, true);
        let _ = window.set_focus();
        held
    }

    /// 別の窓を開くので、作業していた窓へは戻さない。
    pub fn forget_focus(&self) {
        self.focus(|focus| focus.before = None);
    }

    /// 入力を終えたら、作業していた窓へ戻す。ほかの帯へ入力が移った後なら、何もしない。
    pub fn return_focus(&self, window: &WebviewWindow) {
        let before = self.focus(|focus| {
            focus.holder.take_if(|holder| holder == window.label())?;
            focus.before.take()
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

/// 1つのモニターのタスクバーに重ねている窓。
#[cfg(windows)]
struct Strip {
    label: String,
    system: desktop::Overlay,
    anchor: Option<Anchor>,
}

#[cfg(windows)]
impl Strip {
    fn open(app: &AppHandle, index: usize) -> Option<Self> {
        let label = match index {
            0 => MAIN.to_owned(),
            _ => format!("{MAIN}-{index}"),
        };
        let window = match app.get_webview_window(&label) {
            Some(window) => window,
            None => build(app, &label).ok()?,
        };
        let system = system(&window)?;
        let (done, shown) = std::sync::mpsc::channel();
        // ほかのスレッドから頼んだ表示は後回しにされ、先に決めた窓の種類を消してしまう。
        app.run_on_main_thread(move || {
            system.accept_focus(false);
            system.shape(&[]);
            let _ = window.show();
            // 表示する時に、窓の種類が作り直されることがある。
            system.accept_focus(false);
            let _ = done.send(());
        })
        .ok()?;
        shown.recv().ok()?;
        Some(Self {
            label,
            system,
            anchor: None,
        })
    }

    fn follow(&mut self, app: &AppHandle, anchor: Option<Anchor>) {
        if anchor != self.anchor {
            self.anchor = anchor;
            app.state::<Overlays>()
                .with(&self.label, |state| state.anchor = anchor);
            let _ = app.emit_to(&self.label, "anchor", anchor);
        }
        if let Some(anchor) = anchor
            && !self.system.is_at(anchor.monitor)
        {
            self.system.place(anchor.monitor);
        }
        self.system.keep_on_top();
    }
}

/// タスクバーの変化に合わせて窓を置き直し、最前面を保つ。
#[cfg(windows)]
pub fn follow(app: &AppHandle) {
    use std::{thread, time::Duration};

    let (handle, mut strips) = (app.clone(), Vec::<Strip>::new());
    desktop::watch(move || {
        let mut anchors = vec![desktop::main_anchor()];
        if handle.state::<crate::settings::Store>().get().every_monitor {
            anchors.extend(desktop::other_anchors().into_iter().map(Some));
        }
        while strips.len() < anchors.len() {
            let Some(strip) = Strip::open(&handle, strips.len()) else {
                break;
            };
            strips.push(strip);
        }
        // 外したモニターの分は、つなぎ直した時のために隠して残す。
        for (index, strip) in strips.iter_mut().enumerate() {
            strip.follow(&handle, anchors.get(index).copied().flatten());
        }
    });

    let handle = app.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(80));
            // 閉じている間も読み、古い押下を次に持ち越さない。
            let Some((x, y)) = desktop::clicked() else {
                continue;
            };
            let missed: Vec<String> = handle.state::<Overlays>().all(|all| {
                all.iter()
                    .filter(|(_, state)| state.open && !state.contains(x, y))
                    .map(|(label, _)| label.clone())
                    .collect()
            });
            for label in missed {
                let _ = handle.emit_to(label, "clicked-outside", ());
            }
        }
    });
}

/// 開発用。カーソルが見えている部分の上にある時だけ、クリックを受け取る。
#[cfg(not(windows))]
pub fn follow(app: &AppHandle) {
    use std::{thread, time::Duration};

    let Some(window) = app.get_webview_window(MAIN) else {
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
    app.state::<Overlays>()
        .with(MAIN, |state| state.anchor = Some(anchor));
    let _ = app.emit_to(MAIN, "anchor", Some(anchor));
    let app = app.clone();
    thread::spawn(move || {
        let mut through = None;
        loop {
            thread::sleep(Duration::from_millis(50));
            let Ok(cursor) = window.cursor_position() else {
                continue;
            };
            let (x, y) = (cursor.x as i32 - rect.left, cursor.y as i32 - rect.top);
            let overlay = app.state::<Overlays>();
            let inside = overlay.with(MAIN, |state| {
                state.parts.iter().any(|part| part.contains(x, y))
            });
            if through != Some(!inside) {
                through = Some(!inside);
                let _ = window.set_ignore_cursor_events(!inside);
            }
        }
    });
}
