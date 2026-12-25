//! Win32 の実装。

use std::{
    ffi::c_void,
    mem,
    sync::{Mutex, PoisonError},
    thread,
    time::Duration,
};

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
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
            Recovery::{
                RESTART_NO_CRASH, RESTART_NO_HANG, RESTART_NO_REBOOT, RegisterApplicationRestart,
            },
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            Threading::{AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId},
            Variant::VARIANT,
        },
        UI::{
            Accessibility::{
                AutomationElementMode_None, CUIAutomation8, HWINEVENTHOOK, IUIAutomation2,
                SetWinEventHook, TreeScope_Descendants, UIA_AutomationIdPropertyId,
                UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId, UIA_ClassNamePropertyId,
                UIA_ControlTypePropertyId,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
            WindowsAndMessaging::{
                BringWindowToTop, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, EnumWindows,
                FindWindowExW, FindWindowW, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetCursorPos,
                GetForegroundWindow, GetMessageW, GetShellWindow, GetWindowLongPtrW, GetWindowRect,
                GetWindowTextW, GetWindowThreadProcessId, HWND_TOPMOST, IsIconic, IsWindow,
                IsWindowVisible, IsZoomed, MSG, SW_RESTORE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
                SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SetForegroundWindow, SetWindowLongPtrW,
                SetWindowPos, ShowWindow, WINEVENT_OUTOFCONTEXT, WS_CAPTION, WS_EX_APPWINDOW,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
            },
        },
    },
    core::{BOOL, PCWSTR, PWSTR, w},
};

use super::{Anchor, Rect, Window};

/// 通知領域の位置が取れない時に空ける幅。倍率100%での値。
const TRAY: i32 = 240;
/// デスクトップ、タスクバー、窓の切り替えの画面。
const SHELL: [&str; 5] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "XamlExplorerHostIslandWindow",
];
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// タスクバーの空きが変わったかもしれない手がかりを、見に行く間隔。
const CHECK_EVERY: Duration = Duration::from_secs(1);
/// 手がかりが変わらない間に、空きを測る間隔。測るたびに Explorer を働かせるので、控えめにする。
const MEASURE_AFTER: u32 = 10;
/// Explorer が応じない時に、あきらめるまでの時間（ミリ秒）。
const ANSWERS_IN: u32 = 1000;

/// MSIX として動いている時の、パッケージの名前。そうでなければ None。
pub fn package_family() -> Option<String> {
    let mut name = [0; 256];
    let mut length = name.len() as u32;
    let result =
        unsafe { GetCurrentPackageFamilyName(&mut length, Some(PWSTR(name.as_mut_ptr()))) };
    (result == ERROR_SUCCESS)
        .then(|| String::from_utf16_lossy(&name[..(length as usize).saturating_sub(1)]))
}

/// 更新のために閉じられた後、Windows に開き直してもらう。落ちた時や PC を再起動した時は対象にしない。
pub fn reopen_after_update() {
    let only_updates = RESTART_NO_CRASH | RESTART_NO_HANG | RESTART_NO_REBOOT;
    let _ = unsafe { RegisterApplicationRestart(PCWSTR::null(), only_updates) };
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

fn main_taskbar() -> Option<HWND> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()
}

fn other_taskbars() -> Vec<HWND> {
    let mut taskbars: Vec<HWND> = Vec::new();
    while let Ok(next) = unsafe {
        FindWindowExW(
            None,
            taskbars.last().copied(),
            w!("Shell_SecondaryTrayWnd"),
            None,
        )
    } {
        taskbars.push(next);
    }
    taskbars.retain(|taskbar| unsafe { IsWindowVisible(*taskbar) }.as_bool());
    taskbars
}

/// メインのモニターで帯を置く場所。Explorer の再起動中など、タスクバーがない間は None。
pub fn main_anchor() -> Option<Anchor> {
    anchor_on(main_taskbar()?)
}

/// ほかのモニターで帯を置く場所。左にあるモニターから並べる。
pub fn other_anchors() -> Vec<Anchor> {
    let mut anchors: Vec<Anchor> = other_taskbars().into_iter().filter_map(anchor_on).collect();
    anchors.sort_by_key(|anchor| (anchor.monitor.left, anchor.monitor.top));
    anchors
}

fn anchor_on(taskbar: HWND) -> Option<Anchor> {
    let rect = rect_of(taskbar)?;
    let monitor = monitor_of(taskbar)?;
    let anchor = Anchor {
        monitor,
        // 自動的に隠す設定では、画面の外へ出ている。
        taskbar: Rect {
            left: rect.left.max(monitor.left),
            top: rect.top.min(monitor.bottom),
            right: rect.right.min(monitor.right),
            bottom: rect.bottom.min(monitor.bottom),
        },
        right: monitor.right,
        room: None,
        dark: !uses_light_theme(),
        covered: is_covered(monitor),
    };
    if !is_along_bottom(rect, monitor) {
        // 上や左右に置いたタスクバーには重ねず、画面の右下に浮かべる。
        let beside = rect.width() < rect.height() && rect.left > monitor.left;
        return Some(Anchor {
            taskbar: Rect {
                top: monitor.bottom,
                ..monitor
            },
            right: if beside { rect.left } else { monitor.right },
            ..anchor
        });
    }
    let gap = GAPS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|gap| gap.is_of(taskbar, rect))
        .copied();
    let scale = unsafe { GetDpiForWindow(taskbar) }.max(96) as i32;
    Some(Anchor {
        right: gap
            .map(|gap| gap.right)
            .or_else(|| tray_of(taskbar, rect))
            .unwrap_or(rect.right - TRAY * scale / 96),
        room: gap.map(|gap| gap.right - gap.left),
        ..anchor
    })
}

fn is_along_bottom(taskbar: Rect, monitor: Rect) -> bool {
    taskbar.width() > taskbar.height() && taskbar.top > i32::midpoint(monitor.top, monitor.bottom)
}

/// 通知領域の左端。メイン以外のタスクバーには、この窓がない。
fn tray_of(taskbar: HWND, rect: Rect) -> Option<i32> {
    unsafe { FindWindowExW(Some(taskbar), None, w!("TrayNotifyWnd"), None) }
        .ok()
        .and_then(rect_of)
        .filter(|tray| tray.width() > 0 && tray.left > rect.left)
        .map(|tray| tray.left)
}

/// タスクバーの、アプリのアイコンと時計や通知領域の間。
#[derive(Clone, Copy, PartialEq)]
struct Gap {
    taskbar: isize,
    /// 測った時の、タスクバーの左右の端。
    span: (i32, i32),
    left: i32,
    right: i32,
}

impl Gap {
    fn is_of(self, taskbar: HWND, rect: Rect) -> bool {
        self.taskbar == taskbar.0 as isize && self.span == (rect.left, rect.right)
    }
}

static GAPS: Mutex<Vec<Gap>> = Mutex::new(Vec::new());

/// 空きが変わったかもしれないと分かる手がかり。どれも Explorer に尋ねずに読める。
#[derive(PartialEq)]
struct Signs {
    windows: Vec<(isize, Option<Rect>)>,
    taskbars: Vec<(isize, Option<Rect>, Option<i32>, bool)>,
}

fn signs() -> Signs {
    let mut windows: Vec<_> = plain_windows()
        .into_iter()
        .map(|window| (window.0 as isize, monitor_of(window)))
        .collect();
    // 重なりの順は、空きに関わらない。
    windows.sort_by_key(|(window, _)| *window);
    let taskbars = main_taskbar()
        .into_iter()
        .chain(other_taskbars())
        .map(|taskbar| {
            let rect = rect_of(taskbar);
            (
                taskbar.0 as isize,
                rect,
                rect.and_then(|rect| tray_of(taskbar, rect)),
                monitor_of(taskbar).is_some_and(is_covered),
            )
        })
        .collect();
    Signs { windows, taskbars }
}

/// 空きを測り続ける。Explorer の返事を待つので、専用のスレッドで動かす。
fn measure_gaps() {
    // このスレッドを終えるまで使うので、対になる片付けは要らない。
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let Ok(automation) = automation() else {
        return;
    };
    let (mut seen, mut calm) = (None, 0_u32);
    loop {
        let now = signs();
        calm = if seen.as_ref() == Some(&now) {
            calm + 1
        } else {
            0
        };
        seen = Some(now);
        // 変わった直後は、タスクバーのボタンがまだ動いていることがあるので、続けて測る。
        if (calm < 3 || calm.is_multiple_of(MEASURE_AFTER)) && measure(&automation) {
            calm = 0;
        }
        thread::sleep(CHECK_EVERY);
    }
}

/// すべてのタスクバーの空きを測る。前と変わったかを返す。
fn measure(automation: &IUIAutomation2) -> bool {
    let old = GAPS.lock().map(|gaps| gaps.clone()).unwrap_or_default();
    let gaps: Vec<Gap> = main_taskbar()
        .into_iter()
        .chain(other_taskbars())
        .filter_map(|taskbar| {
            let rect = rect_of(taskbar)?;
            let before = old.iter().find(|gap| gap.is_of(taskbar, rect)).copied();
            // 帯も隠れている間は測らない。Explorer が忙しくて読めない間も、前の値を使い続ける。
            if before.is_some() && monitor_of(taskbar).is_some_and(is_covered) {
                return before;
            }
            gap_of(automation, taskbar, rect).ok().flatten().or(before)
        })
        .collect();
    let changed = gaps != old;
    *GAPS.lock().unwrap_or_else(PoisonError::into_inner) = gaps;
    changed
}

fn automation() -> windows::core::Result<IUIAutomation2> {
    unsafe {
        let automation: IUIAutomation2 =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        automation.SetConnectionTimeout(ANSWERS_IN)?;
        automation.SetTransactionTimeout(ANSWERS_IN)?;
        Ok(automation)
    }
}

/// 並んでいるボタンの位置から空きを出す。通知領域と時計のボタンは、種類の名前で見分ける。
/// ボタンの名前には開いているアプリが分かるものもあるので、読まない。
fn gap_of(
    automation: &IUIAutomation2,
    taskbar: HWND,
    rect: Rect,
) -> windows::core::Result<Option<Gap>> {
    let (mut others, mut tray) = (Vec::new(), None::<i32>);
    let mut right = rect.right;
    unsafe {
        let wanted = automation.CreateCacheRequest()?;
        wanted.AddProperty(UIA_BoundingRectanglePropertyId)?;
        wanted.AddProperty(UIA_ClassNamePropertyId)?;
        // 読むのは受け取った値だけなので、Explorer の側に後から尋ねるための参照は作らない。
        wanted.SetAutomationElementMode(AutomationElementMode_None)?;
        let bar = automation.ElementFromHandle(taskbar)?;
        // 左揃えにすると、天気などのウィジェットが通知領域のすぐ左に来る。
        if is_left_aligned() {
            let widgets = automation.CreatePropertyCondition(
                UIA_AutomationIdPropertyId,
                &VARIANT::from("WidgetsButton"),
            )?;
            if let Ok(found) = bar.FindFirstBuildCache(TreeScope_Descendants, &widgets, &wanted) {
                let place = Rect::from(found.CachedBoundingRectangle()?);
                if place.width() > 0 && place.left > i32::midpoint(rect.left, rect.right) {
                    right = place.left;
                }
            }
        }
        let buttons = automation.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_ButtonControlTypeId.0),
        )?;
        let found = bar.FindAllBuildCache(TreeScope_Descendants, &buttons, &wanted)?;
        for index in 0..found.Length()? {
            let button = found.GetElement(index)?;
            let place = Rect::from(button.CachedBoundingRectangle()?);
            if place.width() <= 0 {
                continue;
            }
            let class = button.CachedClassName()?.to_string();
            if class.starts_with("SystemTray.") {
                tray = Some(tray.map_or(place.left, |left| left.min(place.left)));
            } else {
                others.push(place);
            }
        }
    }
    // 時計を出していないモニターでは、タスクバーの端まで空いている。
    if let Some(left) = tray.or_else(|| tray_of(taskbar, rect)) {
        right = right.min(left);
    }
    // 種類の名前で見分けられない通知領域のボタンも、ここで除ける。
    let apps = others
        .iter()
        .filter(|place| place.left < right)
        .map(|place| place.right)
        .max();
    Ok(apps.map(|left| Gap {
        taskbar: taskbar.0 as isize,
        span: (rect.left, rect.right),
        left,
        right,
    }))
}

/// 利用者が作業しているモニター。Perch 自身や Windows の窓が前にある間は None。
pub fn working_monitor() -> Option<Rect> {
    // スタート、隠れたアイコン、音量などのパネルを開いただけでは、作業する画面は変わらない。
    let passing = [
        "Windows.UI.Core.CoreWindow",
        "TopLevelWindowForOverflowXamlIsland",
        "ControlCenterWindow",
    ];
    let front = handle(front_window()?.handle);
    let class = class_of(front);
    if SHELL.contains(&class.as_str()) || passing.contains(&class.as_str()) {
        return None;
    }
    monitor_of(front)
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
    user_setting(
        w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
        w!("SystemUsesLightTheme"),
    ) != Some(0)
}

/// タスクバーのアイコンを左に寄せているか。
fn is_left_aligned() -> bool {
    user_setting(
        w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"),
        w!("TaskbarAl"),
    ) == Some(0)
}

/// Windows の設定の値。利用者が一度も変えていなければ None。
fn user_setting(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0_u32;
    let mut size = mem::size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    (result == ERROR_SUCCESS).then_some(value)
}

fn is_covered(monitor: Rect) -> bool {
    let front = unsafe { GetForegroundWindow() };
    if front.is_invalid() {
        return false;
    }
    if monitor_of(front) == Some(monitor) {
        return process_of(front) != unsafe { GetCurrentProcessId() }
            && is_full_screen(front, monitor);
    }
    // 別のモニターで作業している間も、こちらの全画面の動画などは出たままになる。
    let bottom = (
        i32::midpoint(monitor.left, monitor.right),
        monitor.bottom - 1,
    );
    window_at(bottom).is_some_and(|window| is_full_screen(window, monitor))
}

/// この位置で一番上に見える、ふつうの窓。
fn window_at((x, y): (i32, i32)) -> Option<HWND> {
    plain_windows()
        .into_iter()
        .find(|window| rect_of(*window).is_some_and(|rect| rect.contains(x, y)))
}

/// 見えている、ふつうの窓。上にあるものから並べる。タスクバーや、ほかのソフトが重ねる飾りは数えない。
fn plain_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
        let decoration =
            WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0;
        if unsafe { IsWindowVisible(window) }.as_bool()
            && style & decoration == 0
            && !unsafe { IsIconic(window) }.as_bool()
            && !is_cloaked(window)
        {
            list.push(window);
        }
        true.into()
    }
    let mut windows: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) };
    windows
}

fn is_full_screen(window: HWND, monitor: Rect) -> bool {
    // デスクトップ自体も、画面いっぱいの窓として見える。
    rect_of(window).is_some_and(|rect| {
        rect.left <= monitor.left
            && rect.top <= monitor.top
            && rect.right >= monitor.right
            && rect.bottom >= monitor.bottom
    }) && !SHELL.contains(&class_of(window).as_str())
        && !is_maximized(window)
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

/// Perch の窓が前にあれば、その下にある、ほかのアプリの窓を前に出す。
pub fn give_way() {
    let me = unsafe { GetCurrentProcessId() };
    if process_of(unsafe { GetForegroundWindow() }) != me {
        return;
    }
    let next = plain_windows()
        .into_iter()
        .find(|window| process_of(*window) != me)
        .unwrap_or_else(|| unsafe { GetShellWindow() });
    bring_forward(next);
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

    /// 倍率の違うモニターへ移すと、窓の大きさが変えられてしまうことがある。
    pub fn is_at(self, rect: Rect) -> bool {
        rect_of(handle(self.0)) == Some(rect)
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

/// 前回の呼び出しからマウスのボタンが押されていれば、いまのカーソルの位置。
pub fn clicked() -> Option<(i32, i32)> {
    let pressed = [VK_LBUTTON, VK_RBUTTON]
        .map(|button| unsafe { GetAsyncKeyState(i32::from(button.0)) } != 0)
        .contains(&true);
    if pressed { cursor() } else { None }
}

pub fn cursor() -> Option<(i32, i32)> {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.ok()?;
    Some((at.x, at.y))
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
    thread::spawn(measure_gaps);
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
