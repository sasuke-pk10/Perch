//! タスクバーに常駐する Perch の本体。窓と OS の橋渡しだけを行い、見た目は `ui/` が持つ。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod overlay;
#[cfg(any(windows, test))]
mod roost;
mod settings;
mod updates;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

use overlay::{Opened, Overlay};
use perch_platform::{
    desktop::{self, Anchor, Rect, Window},
    hub::{Hub, ToUi},
    link::{self, Link},
    wsl::{Distribution, HookChange, Wsl},
};
use perch_proto::{AgentMessage, Session, UiMessage};
use settings::{Settings, Store};
use tauri::{
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent, Wry,
    image::Image,
    include_image,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};
use updates::{Report, Updates};

const SETTINGS: &str = "settings";
/// メニューの、帯を引っ込める項目の文。
const TUCK: &str = "鳥を引っ込める";
const RECALL: &str = "鳥を呼び戻す";

/// セッションごとの、利用者が最後に使っていた窓。
#[derive(Default)]
struct Places(Mutex<HashMap<String, Place>>);

struct Place {
    window: Option<Window>,
    /// 窓を閉じて開き直した時に、題名から探す手がかり。
    folder: String,
}

impl Place {
    fn new(session: &Session, window: Option<Window>) -> Self {
        let folder = session.cwd.rsplit('/').next().unwrap_or_default();
        Self {
            window,
            folder: folder.to_owned(),
        }
    }
}

impl Places {
    fn note(&self, hub: &Hub, message: &ToUi) {
        let ToUi::Message(message) = message else {
            return;
        };
        let mut places = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match message {
            // つなぐ前から動いていたものなので、いま前にある窓とは関係がない。
            AgentMessage::Snapshot { sessions, .. } => {
                places.retain(|id, _| sessions.iter().any(|session| session.id == *id));
                for session in sessions {
                    places
                        .entry(session.id.clone())
                        .or_insert_with(|| Place::new(session, None));
                }
            }
            AgentMessage::SessionChanged { session } => {
                places
                    .entry(session.id.clone())
                    .or_insert_with(|| Place::new(session, desktop::front_window()));
            }
            AgentMessage::Submitted { session_id } => {
                if let (Some(window), Some(session)) =
                    (desktop::front_window(), hub.session(session_id))
                {
                    places.insert(session_id.clone(), Place::new(session, Some(window)));
                }
            }
            AgentMessage::SessionEnded { session_id } => drop(places.remove(session_id)),
            _ => {}
        }
    }

    fn jump(&self, session_id: &str) -> bool {
        let places = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(place) = places.get(session_id) else {
            return false;
        };
        place.window.is_some_and(desktop::raise)
            || (!place.folder.is_empty()
                && desktop::find_window(&place.folder).is_some_and(desktop::raise))
    }
}

#[tauri::command]
fn attach(link: State<'_, Link>) {
    link.show_everything();
}

#[tauri::command]
fn send(message: UiMessage, link: State<'_, Link>, places: State<'_, Places>) -> bool {
    if let UiMessage::Jump { session_id } = &message {
        return places.jump(session_id);
    }
    link.send(message);
    true
}

#[tauri::command]
fn anchor(overlay: State<'_, Overlay>) -> Option<Anchor> {
    overlay.anchor()
}

#[tauri::command]
fn shape(
    window: WebviewWindow,
    overlay: State<'_, Overlay>,
    parts: Vec<Rect>,
    open: Option<Opened>,
) {
    overlay.shape(&window, parts, open);
}

struct Tuck(MenuItem<Wry>);

#[tauri::command]
fn tucked(item: State<'_, Tuck>, on: bool) {
    let _ = item.0.set_text(if on { RECALL } else { TUCK });
}

#[tauri::command]
fn take_focus(window: WebviewWindow, overlay: State<'_, Overlay>) {
    overlay.take_focus(&window);
}

#[tauri::command]
fn return_focus(window: WebviewWindow, overlay: State<'_, Overlay>) {
    overlay.return_focus(&window);
}

/// 帯を右クリックした時のメニュー。閉じるまで戻らない。
#[tauri::command(async)]
fn open_menu(window: WebviewWindow, overlay: State<'_, Overlay>, menu: State<'_, Menu<Wry>>) {
    let writing = overlay.take_focus(&window);
    let _ = window.popup_menu(&*menu);
    // 選んだ項目の知らせは先に並んでいるので、1往復すれば処理が済んでいる。
    let (done, passed) = std::sync::mpsc::channel();
    let asked = window.run_on_main_thread(move || {
        let _ = done.send(());
    });
    if asked.is_ok() {
        let _ = passed.recv();
    }
    // 返答を書いている途中なら、そのまま続きを書ける。
    if !writing {
        overlay.return_focus(&window);
    }
}

#[tauri::command]
fn updates(updates: State<'_, Updates>) -> Report {
    updates.report()
}

#[tauri::command(async)]
fn check_updates(app: AppHandle, updates: State<'_, Updates>) {
    updates.check(&app);
}

#[tauri::command(async)]
fn install_update(app: AppHandle, window: WebviewWindow, updates: State<'_, Updates>) {
    updates.install(&app, &window);
}

/// CLI の出力に含まれるリンクなので、ブラウザで開くもの以外は通さない。
#[tauri::command]
fn open_link(app: AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;

    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("開けないリンクです".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn settings(store: State<'_, Store>) -> Settings {
    store.get()
}

#[tauri::command]
fn save_settings(app: AppHandle, store: State<'_, Store>, next: Settings) -> Result<(), String> {
    store.set(next.clone()).map_err(|error| error.to_string())?;
    app.emit("settings", next)
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn distributions(wsl: State<'_, Wsl>) -> Result<Vec<Distribution>, String> {
    wsl.distributions().map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn is_installed(wsl: State<'_, Wsl>, name: String) -> Result<bool, String> {
    wsl.is_installed(&name).map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn hook_change(wsl: State<'_, Wsl>, name: String, cli: String) -> Result<HookChange, String> {
    wsl.hook_change(&name, &cli)
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn set_hooks(wsl: State<'_, Wsl>, name: String, cli: String, on: bool) -> Result<(), String> {
    wsl.set_hooks(&name, &cli, on)
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn install(wsl: State<'_, Wsl>, link: State<'_, Link>, name: String) -> Result<(), String> {
    let installed = wsl.install(&name);
    // シェルの設定だけを変えられなかった時も、つなぐ準備はできている。
    link.connect(&name);
    installed.map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn remove(wsl: State<'_, Wsl>, name: String) -> Result<(), String> {
    wsl.remove(&name).map_err(|error| error.to_string())
}

/// `section` は、開いた時に見せたい場所。
fn open_settings(app: &AppHandle, section: &str) {
    if let Some(window) = app.get_webview_window(SETTINGS) {
        let _ = app.emit_to(SETTINGS, "section", section);
        let _ = window.unminimize();
        let _ = window.set_focus();
        return;
    }
    let window = WebviewWindowBuilder::new(
        app,
        SETTINGS,
        WebviewUrl::App(format!("settings.html#{section}").into()),
    )
    .title("Perchlet の設定")
    .inner_size(560.0, 640.0)
    .min_inner_size(420.0, 420.0)
    .icon(small_icon(app))
    .and_then(WebviewWindowBuilder::build);
    // 作っただけでは、作業中の窓の後ろに開くことがある。
    if let Ok(window) = window {
        let _ = window.set_focus();
    }
}

/// 窓を作る処理は、メニューの知らせを受けたスレッドの上では待ち合わせで固まることがある。
fn later(app: &AppHandle, run: impl FnOnce(&AppHandle) + Send + 'static) {
    app.state::<Overlay>().forget_focus();
    let app = app.clone();
    std::thread::spawn(move || run(&app));
}

/// 大きい絵を縮めると目が潰れるので、通知領域とタイトルバーには、その倍率の大きさで描いたものを出す。
fn small_icon(app: &AppHandle) -> Image<'static> {
    let monitor = app.primary_monitor().ok().flatten();
    match monitor.map_or(1.0, |monitor| monitor.scale_factor()) {
        ..1.25 => include_image!("icons/tray-16.png"),
        ..2.0 => include_image!("icons/tray-24.png"),
        _ => include_image!("icons/tray-32.png"),
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            open_settings(app, "");
        }))
        .plugin(tauri_plugin_opener::init())
        .manage(Overlay::default())
        .manage(Places::default())
        .invoke_handler(tauri::generate_handler![
            attach,
            send,
            anchor,
            shape,
            take_focus,
            return_focus,
            open_menu,
            tucked,
            open_link,
            settings,
            save_settings,
            distributions,
            is_installed,
            install,
            remove,
            hook_change,
            set_hooks,
            updates,
            check_updates,
            install_update,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            desktop::reopen_after_update();
            let config = app.path().app_config_dir()?;
            app.manage(Updates::new(config.join("update-checked")));
            let store = Store::open(config.join("settings.json"));
            let first_time = store.is_new();
            if first_time {
                // 何も変えなくても、次からは設定の画面を開かない。
                let _ = store.set(store.get());
            }
            app.manage(store);

            let resources = app.path().resource_dir()?.join("resources");
            // MSIX では、AppData に書いたものが WSL から見えない場所へ振り替えられる。
            // 振り替えの対象にならず、削除すれば一緒に消える、パッケージ専用の場所を使う。
            let wake: PathBuf = match std::env::var_os("PERCH_WAKE_DIR") {
                Some(dir) => dir.into(),
                None => {
                    let local = app.path().local_data_dir()?;
                    match desktop::package_family() {
                        Some(family) => local.join("Packages").join(family).join("LocalState"),
                        None => local.join("Perch"),
                    }
                    .join("wake")
                }
            };
            let wsl = Wsl::new(&resources, wake.clone(), env!("PERCH_AGENT_BUILD"));
            app.manage(wsl.clone());
            let link = link::start(wsl, wake, move |hub, message| {
                handle.state::<Places>().note(hub, &message);
                let _ = handle.emit("agent", message);
            })?;
            app.manage(link);

            overlay::build(app.handle())?;
            overlay::follow(app.handle());
            updates::follow(app.handle());

            let open = MenuItem::with_id(app, "settings", "設定", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Perchlet を終了", true, None::<&str>)?;
            let update = MenuItem::with_id(app, "update", "更新を確認", true, None::<&str>)?;
            let tuck = MenuItem::with_id(app, "tuck", TUCK, true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &update, &tuck, &quit])?;
            // 帯の右クリックでも、同じものを出す。
            app.manage(menu.clone());
            app.manage(update);
            app.manage(Tuck(tuck));
            TrayIconBuilder::new()
                .icon(small_icon(app.handle()))
                .tooltip("Perchlet")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "settings" => later(app, |app| open_settings(app, "")),
                    "update" => {
                        // 設定を開く間に自動の確認が終わっても、押した時に書いてあったことだけをする。
                        let install = app.state::<Updates>().is_found();
                        later(app, move |app| {
                            open_settings(app, "update");
                            let updates = app.state::<Updates>();
                            match app.get_webview_window(SETTINGS) {
                                Some(window) if install => updates.install(app, &window),
                                _ => updates.check(app),
                            }
                        });
                    }
                    "tuck" => overlay::toggle_tuck(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            if first_time {
                open_settings(app.handle(), "");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // 閉じてからでは、Windows が帯の窓を前面に選び、作業中の窓へ文字が入らなくなる。
            if window.label() == SETTINGS && matches!(event, WindowEvent::CloseRequested { .. }) {
                desktop::give_way();
            }
        })
        .build(tauri::generate_context!())
        .expect("Perchlet を起動できません")
        .run(|_, event| {
            // 設定の窓を閉じても、帯は残る。
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event
                && code.is_none()
            {
                api.prevent_exit();
            }
        });
}
