//! タスクバーに常駐する Perch の本体。窓と OS の橋渡しだけを行い、見た目は `ui/` が持つ。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod overlay;
mod settings;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

use overlay::Overlay;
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
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};

const SETTINGS: &str = "settings";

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
fn shape(window: WebviewWindow, overlay: State<'_, Overlay>, parts: Vec<Rect>, open: bool) {
    overlay.shape(&window, parts, open);
}

#[tauri::command]
fn take_focus(window: WebviewWindow, overlay: State<'_, Overlay>) {
    overlay.take_focus(&window);
}

#[tauri::command]
fn return_focus(window: WebviewWindow, overlay: State<'_, Overlay>) {
    overlay.return_focus(&window);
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

fn open_settings(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(SETTINGS) {
        let _ = window.unminimize();
        let _ = window.set_focus();
        return;
    }
    let _ = WebviewWindowBuilder::new(app, SETTINGS, WebviewUrl::App("settings.html".into()))
        .title("Perchlet の設定")
        .inner_size(560.0, 640.0)
        .min_inner_size(420.0, 420.0)
        .build();
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            open_settings(app);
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
            open_link,
            settings,
            save_settings,
            distributions,
            is_installed,
            install,
            remove,
            hook_change,
            set_hooks,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let store = Store::open(app.path().app_config_dir()?.join("settings.json"));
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
                let _ = handle.emit_to(overlay::LABEL, "agent", message);
            })?;
            app.manage(link);

            WebviewWindowBuilder::new(app, overlay::LABEL, WebviewUrl::App("overlay.html".into()))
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
                .build()?;
            overlay::follow(app.handle());

            let open = MenuItem::with_id(app, "settings", "設定", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Perchlet を終了", true, None::<&str>)?;
            let mut tray = TrayIconBuilder::new()
                .tooltip("Perchlet")
                .menu(&Menu::with_items(app, &[&open, &quit])?)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "settings" => open_settings(app),
                    _ => app.exit(0),
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            if first_time {
                open_settings(app.handle());
            }
            Ok(())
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
