//! Win32 の実装。

use std::{ffi::c_void, mem, sync::Mutex, thread, time::Duration};

use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HWND, LPARAM, POINT, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            Gdi::{
                CombineRgn, CreateRectRgn, DeleteObject, GetMonitorInfoW, HRGN,
                MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, RGN_OR, SetWindowRgn,
            },
        },
        Storage::Packaging::Appx::GetCurrentPackageFamilyName,
        System::{
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            Threading::{AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId},
        },
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook},
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
            WindowsAndMessaging::{
                BringWindowToTop, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, EnumWindows,
                FindWindowExW, FindWindowW, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetCursorPos,
                GetForegroundWindow, GetMessageW, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
                GetWindowThreadProcessId, HWND_TOPMOST, IsIconic, IsWindow, IsWindowVisible,
                IsZoomed, MSG, SW_RESTORE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
                SWP_NOOWNERZORDER, SWP_NOSIZE, SetForegroundWindow, SetWindowLongPtrW,
                SetWindowPos, ShowWindow, WINEVENT_OUTOFCONTEXT, WS_CAPTION, WS_EX_APPWINDOW,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
            },
        },
    },
    core::{BOOL, PWSTR, w},
};

use super::{Anchor, Rect, Window};

/// 通知領域の位置が取れない時に空ける幅。倍率100%での値。
const TRAY: i32 = 240;
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// MSIX として動いている時の、パッケージの名前。そうでなければ None。
pub fn package_family() -> Option<String> {
    let mut name = [0; 256];
    let mut length = name.len() as u32;
    let result =
        unsafe { GetCurrentPackageFamilyName(&mut length, Some(PWSTR(name.as_mut_ptr()))) };
    (result == ERROR_SUCCESS)
        .then(|| String::from_utf16_lossy(&name[..(length as usize).saturating_sub(1)]))
}

impl From<RECT> for Rect {
    fn from(rect: RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

fn handle(window: isize) -> HWND {
    HWND(window as *mut c_void)
}

fn rect_of(window: HWND) -> Option<Rect> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    Some(rect.into())
}

/// Explorer の再起動中など、タスクバーがない間は None。
pub fn anchor() -> Option<Anchor> {
    let taskbar = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()?;
    let rect = rect_of(taskbar)?;
    let monitor = monitor_of(taskbar)?;
    let scale = unsafe { GetDpiForWindow(taskbar) }.max(96) as i32;
    let tray = unsafe { FindWindowExW(Some(taskbar), None, w!("TrayNotifyWnd"), None) }
        .ok()
        .and_then(rect_of)
        .filter(|tray| tray.width() > 0 && tray.left > rect.left);
    Some(Anchor {
        monitor,
        // 自動的に隠す設定では、画面の外へ出ている。
        taskbar: Rect {
            left: rect.left.max(monitor.left),
            top: rect.top.min(monitor.bottom),
            right: rect.right.min(monitor.right),
            bottom: rect.bottom.min(monitor.bottom),
        },
        right: tray.map_or(rect.right - TRAY * scale / 96, |tray| tray.left),
        dark: !uses_light_theme(),
        covered: is_covered(monitor),
    })
}

fn monitor_of(window: HWND) -> Option<Rect> {
    let mut info = MONITORINFO {
        cbSize: mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY) };
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then(|| info.rcMonitor.into())
}

fn uses_light_theme() -> bool {
    let mut value = 1_u32;
    let mut size = mem::size_of::<u32>() as u32;
    let _ = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    value != 0
}

fn is_covered(monitor: Rect) -> bool {
    let front = unsafe { GetForegroundWindow() };
    if front.is_invalid() || process_of(front) == unsafe { GetCurrentProcessId() } {
        return false;
    }
    // デスクトップ自体も、画面いっぱいの窓として見える。
    let shell = [
        "Progman",
        "WorkerW",
        "Shell_TrayWnd",
        "XamlExplorerHostIslandWindow",
    ];
    rect_of(front).is_some_and(|rect| {
        rect.left <= monitor.left
            && rect.top <= monitor.top
            && rect.right >= monitor.right
            && rect.bottom >= monitor.bottom
    }) && !shell.contains(&class_of(front).as_str())
        && !is_maximized(front)
}

/// タスクバーを自動的に隠す設定では、最大化した窓も画面全体を覆う。全画面の窓には枠がない。
fn is_maximized(window: HWND) -> bool {
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32;
    unsafe { IsZoomed(window) }.as_bool() && style & WS_CAPTION.0 == WS_CAPTION.0
}

fn class_of(window: HWND) -> String {
    let mut name = [0; 256];
    let length = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..length.max(0) as usize])
}

fn title_of(window: HWND) -> String {
    let mut title = [0; 512];
    let length = unsafe { GetWindowTextW(window, &mut title) };
    String::from_utf16_lossy(&title[..length.max(0) as usize])
}

fn process_of(window: HWND) -> u32 {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    process
}

/// 利用者が使っている窓。Perch 自身なら None。
pub fn front_window() -> Option<Window> {
    let front = unsafe { GetForegroundWindow() };
    let process = process_of(front);
    (!front.is_invalid() && process != 0 && process != unsafe { GetCurrentProcessId() }).then_some(
        Window {
            handle: front.0 as isize,
            process,
        },
    )
}

/// 窓を前に出す。閉じられていれば false。
pub fn raise(window: Window) -> bool {
    let target = handle(window.handle);
    if !unsafe { IsWindow(Some(target)) }.as_bool() || process_of(target) != window.process {
        return false;
    }
    if unsafe { IsIconic(target) }.as_bool() {
        let _ = unsafe { ShowWindow(target, SW_RESTORE) };
    }
    bring_forward(target)
}

fn bring_forward(target: HWND) -> bool {
    if unsafe { SetForegroundWindow(target) }.as_bool()
        && unsafe { GetForegroundWindow() } == target
    {
        return true;
    }
    // 前面を変えてよいのは入力を受けた側だけなので、いま前にある窓の側に立って頼む。
    let front = unsafe { GetForegroundWindow() };
    let other = unsafe { GetWindowThreadProcessId(front, None) };
    let me = unsafe { GetCurrentThreadId() };
    let attached =
        other != 0 && other != me && unsafe { AttachThreadInput(me, other, true) }.as_bool();
    let _ = unsafe { BringWindowToTop(target) };
    let done = unsafe { SetForegroundWindow(target) }.as_bool();
    if attached {
        let _ = unsafe { AttachThreadInput(me, other, false) };
    }
    done
}

/// 題名にこの語を含む窓。
pub fn find_window(word: &str) -> Option<Window> {
    unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<(HWND, String)>) };
        if unsafe { IsWindowVisible(window) }.as_bool() && !is_cloaked(window) {
            list.push((window, title_of(window)));
        }
        true.into()
    }
    let mut windows: Vec<(HWND, String)> = Vec::new();
    unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) }.ok()?;
    let me = unsafe { GetCurrentProcessId() };
    windows
        .iter()
        .find(|(window, title)| title.contains(word) && process_of(*window) != me)
        .map(|(window, _)| Window {
            handle: window.0 as isize,
            process: process_of(*window),
        })
}

/// 別の仮想デスクトップにあるか、裏で休んでいて見えない窓。
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0_u32;
    let size = mem::size_of::<u32>() as u32;
    let _ =
        unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size) };
    cloaked != 0
}

/// タスクバーに重ねる、フォーカスを奪わない窓。
#[derive(Debug, Clone, Copy)]
pub struct Overlay(isize);

impl Overlay {
    pub fn new(window: isize) -> Self {
        Self(window)
    }

    /// 入力欄を使う間だけ true にする。
    pub fn accept_focus(self, accept: bool) {
        let window = handle(self.0);
        let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
        let mut next = (style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0;
        if accept {
            next &= !WS_EX_NOACTIVATE.0;
        } else {
            next |= WS_EX_NOACTIVATE.0;
        }
        if next != style {
            unsafe { SetWindowLongPtrW(window, GWL_EXSTYLE, next as isize) };
        }
        if accept {
            bring_forward(window);
        }
    }

    pub fn place(self, rect: Rect) {
        let _ = unsafe {
            SetWindowPos(
                handle(self.0),
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        };
    }

    /// タスクバーを押すと、同じ最前面のタスクバーが上に来るので、戻す。
    pub fn keep_on_top(self) {
        // ほかのソフトに最小化されると、利用者には戻す手段がない。
        if unsafe { IsIconic(handle(self.0)) }.as_bool() {
            let _ = unsafe { ShowWindow(handle(self.0), SW_SHOWNOACTIVATE) };
        }
        let _ = unsafe {
            SetWindowPos(
                handle(self.0),
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        };
    }

    /// 見えている形だけを残す。外側は描かれず、クリックも後ろの窓へ届く。
    pub fn shape(self, parts: &[Rect]) {
        unsafe {
            let whole = CreateRectRgn(0, 0, 0, 0);
            for part in parts {
                let part = CreateRectRgn(part.left, part.top, part.right, part.bottom);
                CombineRgn(Some(whole), Some(whole), Some(part), RGN_OR);
                let _ = DeleteObject(part.into());
            }
            // 渡した領域は、成功すると OS のものになる。
            if SetWindowRgn(handle(self.0), Some(whole), true) == 0 {
                let _ = DeleteObject(HRGN::into(whole));
            }
        }
    }
}

/// 前回の呼び出しから、この範囲の外でマウスのボタンが押されたか。
pub fn clicked_outside(parts: &[Rect]) -> bool {
    let pressed = [VK_LBUTTON, VK_RBUTTON]
        .map(|button| unsafe { GetAsyncKeyState(i32::from(button.0)) } != 0)
        .contains(&true);
    let mut at = POINT::default();
    pressed
        && unsafe { GetCursorPos(&mut at) }.is_ok()
        && !parts.iter().any(|part| part.contains(at.x, at.y))
}

static CHANGED: Mutex<Option<Box<dyn FnMut() + Send>>> = Mutex::new(None);

/// 前面の窓が変わるたびと、一定の間隔で呼ぶ。
pub fn watch(changed: impl FnMut() + Send + 'static) {
    unsafe extern "system" fn hooked(
        _: HWINEVENTHOOK,
        _: u32,
        _: HWND,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
    ) {
        notify();
    }
    fn notify() {
        if let Ok(mut changed) = CHANGED.lock()
            && let Some(changed) = changed.as_mut()
        {
            changed();
        }
    }
    if let Ok(mut slot) = CHANGED.lock() {
        *slot = Some(Box::new(changed));
    }
    thread::spawn(|| {
        loop {
            notify();
            thread::sleep(LOOK_EVERY);
        }
    });
    thread::spawn(|| unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(hooked),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    });
}
