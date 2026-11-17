#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod keychain;
mod live;
mod paths;
mod sessions;
mod shell;
mod store;
mod switcher;
mod terminal;
mod tray;
mod util;

#[cfg(test)]
mod e2e_tests;

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use switcher::{Core, TrayModel, UiState};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, RunEvent, State, WebviewWindow, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

/// Logical width of the popover; matches `--width` in ui/style.css.
const POPOVER_WIDTH: f64 = 300.0;

#[derive(Default)]
pub struct Popover {
    last_hidden: Option<Instant>,
    /// Tray icon rect (x, y, w, h) in physical pixels.
    anchor: Option<(f64, f64, f64, f64)>,
}

pub struct AppState {
    pub core: Mutex<Core>,
    pub popover: Mutex<Popover>,
    pub tray_model: Mutex<Option<TrayModel>>,
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, serde::Serialize)]
struct Notice {
    kind: &'static str,
    message: String,
}

/// An inline note in the popover: "error", or "hint" for the restart reminder.
fn notice(app: &AppHandle, kind: &'static str, message: impl Into<String>) {
    let _ = app.emit("notice", Notice { kind, message: message.into() });
}

fn restart_hint(label: &str) -> String {
    format!("Restart open Claude Code sessions to use {label}.")
}


fn snapshot(app: &AppHandle) -> UiState {
    let st = app.state::<AppState>();
    let mut s = lock(&st.core).ui_state();
    s.launch_at_login = app.autolaunch().is_enabled().unwrap_or(false);
    s
}

/// Refreshes the tray, then returns fresh UI state or the error.
fn finish(app: &AppHandle, result: Result<(), String>) -> Result<UiState, String> {
    tray::refresh(app);
    result.map(|_| snapshot(app))
}

// ---------------------------------------------------------------- commands

#[tauri::command]
async fn get_state(app: AppHandle) -> Result<UiState, String> {
    tray::refresh(&app);
    Ok(snapshot(&app))
}

#[tauri::command]
async fn save_current(app: AppHandle, st: State<'_, AppState>, label: Option<String>) -> Result<UiState, String> {
    let r = lock(&st.core).save_current(label).map(|_| ());
    finish(&app, r)
}

#[tauri::command]
async fn switch_account(app: AppHandle, st: State<'_, AppState>, id: String) -> Result<UiState, String> {
    let r = lock(&st.core).switch_to(&id);
    finish(&app, r)
}

#[tauri::command]
async fn rename_account(app: AppHandle, st: State<'_, AppState>, id: String, label: String) -> Result<UiState, String> {
    let r = lock(&st.core).rename(&id, &label);
    finish(&app, r)
}

#[tauri::command]
async fn remove_account(app: AppHandle, st: State<'_, AppState>, id: String) -> Result<UiState, String> {
    let r = lock(&st.core).remove(&id);
    finish(&app, r)
}

#[tauri::command]
async fn add_account(app: AppHandle, email: Option<String>) -> Result<UiState, String> {
    let r = start_login(&app, email);
    finish(&app, r)
}

#[tauri::command]
async fn reopen_terminal(app: AppHandle, st: State<'_, AppState>) -> Result<UiState, String> {
    let email = lock(&st.core).pending_login.as_ref().and_then(|p| p.email.clone());
    let r = terminal::open_login(email.as_deref());
    finish(&app, r)
}

#[tauri::command]
async fn cancel_login(app: AppHandle, st: State<'_, AppState>) -> Result<UiState, String> {
    let r = lock(&st.core).cancel_login();
    finish(&app, r)
}

#[tauri::command]
async fn clear_highlight(app: AppHandle, st: State<'_, AppState>) -> Result<UiState, String> {
    lock(&st.core).clear_highlight();
    Ok(snapshot(&app))
}

#[tauri::command]
async fn set_launch_at_login(app: AppHandle, enabled: bool) -> Result<UiState, String> {
    let al = app.autolaunch();
    let r = if enabled { al.enable() } else { al.disable() };
    r.map_err(|e| format!("Could not change launch at login: {e}"))?;
    Ok(snapshot(&app))
}

#[tauri::command]
async fn set_show_label(app: AppHandle, st: State<'_, AppState>, enabled: bool) -> Result<UiState, String> {
    let r = lock(&st.core).set_show_label(enabled);
    tray::refresh_now(&app);
    r.map(|_| snapshot(&app))
}

/// Native right-click menu for an account row.
#[tauri::command]
async fn account_menu(window: WebviewWindow, st: State<'_, AppState>, id: String) -> Result<(), String> {
    let Some(label) = lock(&st.core).label_of(&id) else { return Ok(()) };
    let folders = lock(&st.core).folders_of(&id);
    let build = || -> tauri::Result<Menu<tauri::Wry>> {
        let none = None::<&str>;
        let menu = Menu::new(&window)?;
        menu.append(&MenuItem::with_id(&window, format!("ctx-terminal:{id}"), "Open Terminal with This Account", true, none)?)?;
        menu.append(&MenuItem::with_id(&window, format!("ctx-folder:{id}"), "Use in Folder…", true, none)?)?;
        if !folders.is_empty() {
            let sub = Submenu::new(&window, format!("Folders ({})", folders.len()), true)?;
            for f in &folders {
                let text = format!("Stop Using in {}", sessions::display_path(f));
                sub.append(&MenuItem::with_id(&window, format!("ctx-unbind:{id}:{f}"), text, true, none)?)?;
            }
            menu.append(&sub)?;
        }
        menu.append(&PredefinedMenuItem::separator(&window)?)?;
        menu.append(&MenuItem::with_id(&window, format!("ctx-rename:{id}"), "Rename…", true, none)?)?;
        menu.append(&MenuItem::with_id(&window, format!("ctx-relogin:{id}"), "Sign In Again…", true, none)?)?;
        menu.append(&PredefinedMenuItem::separator(&window)?)?;
        menu.append(&MenuItem::with_id(&window, format!("ctx-remove:{id}"), format!("Remove “{label}”…"), true, none)?)?;
        Ok(menu)
    };
    let menu = build().map_err(|e| e.to_string())?;
    window.popup_menu(&menu).map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_shell_integration(app: AppHandle, enabled: bool) -> Result<UiState, String> {
    if enabled { shell::install()? } else { shell::uninstall()? }
    Ok(snapshot(&app))
}

#[tauri::command]
fn hide_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

// ------------------------------------------------------------- behaviour

fn start_login(app: &AppHandle, email: Option<String>) -> Result<(), String> {
    let st = app.state::<AppState>();
    let r = lock(&st.core).begin_login(email.clone());
    r?;
    terminal::open_login(email.as_deref())
}

pub fn on_menu(app: &AppHandle, id: &str) {
    let app = app.clone();
    let id = id.to_string();
    match id.as_str() {
        "quit" => app.exit(0),
        "open" => show_popover(&app),
        "noop" => {}
        // Everything below touches the Keychain; keep it off the main thread.
        _ => {
            std::thread::spawn(move || {
                let st = app.state::<AppState>();
                let (verb, arg) = id.split_once(':').unwrap_or((id.as_str(), ""));
                let result = match verb {
                    "add" => start_login(&app, None).map(|_| None),
                    "cancel" => lock(&st.core).cancel_login().map(|_| None),
                    "acct" => {
                        let mut core = lock(&st.core);
                        core.switch_to(arg).map(|_| core.label_of(arg).map(|l| restart_hint(&l)))
                    }
                    "ctx-rename" => {
                        let _ = app.emit("begin-rename", arg);
                        Ok(None)
                    }
                    "ctx-relogin" => {
                        let email = lock(&st.core).store.get(arg).map(|p| p.email.clone());
                        start_login(&app, email).map(|_| None)
                    }
                    "ctx-remove" => confirm_remove(&app, arg).map(|_| None),
                    "ctx-terminal" => {
                        let session = lock(&st.core).open_session(arg);
                        session.and_then(|(p, dir, needs_login)| terminal::open_account(&p, &dir, needs_login, None)).map(|_| None)
                    }
                    "ctx-folder" => use_in_folder(&app, arg),
                    "ctx-unbind" => match arg.split_once(':') {
                        Some((acct, folder)) => lock(&st.core).unbind_folder(acct, folder).map(|_| None),
                        None => Ok(None),
                    },
                    _ => Ok(None),
                };
                // A click flips the check mark natively; always redraw.
                tray::refresh_now(&app);
                let _ = app.emit("state-changed", ());
                match result {
                    Ok(Some(hint)) => notice(&app, "hint", hint),
                    Ok(None) => {}
                    Err(e) => {
                        notice(&app, "error", e);
                        show_popover(&app);
                    }
                }
            });
        }
    }
}

/// Picks a folder, marks it for the account, offers the shell hook if it is
/// not installed, and signs the account's own dir in once if needed.
fn use_in_folder(app: &AppHandle, id: &str) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    let st = app.state::<AppState>();
    let Some(label) = lock(&st.core).label_of(id) else { return Ok(None) };
    let picked = app
        .dialog()
        .file()
        .set_title(format!("Choose a folder for “{label}”"))
        .set_directory(paths::home())
        .blocking_pick_folder()
        .and_then(|p| p.into_path().ok());
    let Some(folder) = picked else {
        show_popover(app);
        return Ok(None);
    };
    let (profile, dir, needs_login) = lock(&st.core).bind_folder(id, &folder)?;

    if !shell::is_installed() {
        let turn_on = app
            .dialog()
            .message(format!(
                "To switch accounts when you cd into a folder, Claude Switch adds one line to {}. You can remove it in Settings.",
                shell::rc_display()
            ))
            .title("Turn on folder accounts?")
            .kind(MessageDialogKind::Info)
            .buttons(MessageDialogButtons::OkCancelCustom("Turn On".into(), "Not Now".into()))
            .blocking_show();
        if turn_on {
            shell::install()?;
        }
    }
    if needs_login {
        terminal::open_account(&profile, &dir, true, Some(&folder))?;
    }
    show_popover(app);
    let where_ = sessions::display_path(&folder.to_string_lossy());
    Ok(Some(if shell::is_installed() {
        format!("Claude Code in {where_} now uses {label}. Open a new terminal tab to pick it up.")
    } else {
        format!("{where_} is marked for {label}. Turn on Folder Accounts in Settings to use it.")
    }))
}

/// Asks with a native alert, then removes the account.
fn confirm_remove(app: &AppHandle, id: &str) -> Result<(), String> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    let st = app.state::<AppState>();
    let Some((label, email)) = lock(&st.core).store.get(id).map(|p| (p.label.clone(), p.email.clone())) else {
        return Ok(());
    };
    let confirmed = app
        .dialog()
        .message(format!(
            "The saved sign-in for {email} is deleted from this computer. Claude Code stays signed in if this account is in use, and you can add it again later."
        ))
        .title(format!("Remove “{label}”?"))
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom("Remove".into(), "Cancel".into()))
        .blocking_show();
    let result = if confirmed { lock(&st.core).remove(id) } else { Ok(()) };
    show_popover(app);
    result
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn toggle_popover(app: &AppHandle, rect: Option<tauri::Rect>) {
    let Some(win) = app.get_webview_window("main") else { return };
    if win.is_visible().unwrap_or(false) {
        let _ = win.hide();
        return;
    }
    {
        let st = app.state::<AppState>();
        let mut p = lock(&st.popover);
        // The click that blurred (and hid) the popover should not reopen it.
        if p.last_hidden.is_some_and(|t| t.elapsed() < Duration::from_millis(250)) {
            return;
        }
        if let Some(r) = rect {
            let scale = win.scale_factor().unwrap_or(1.0);
            let pos = r.position.to_physical::<f64>(scale);
            let size = r.size.to_physical::<f64>(scale);
            p.anchor = Some((pos.x, pos.y, size.width, size.height));
        }
    }
    show_popover(app);
}

pub fn show_popover(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else { return };
    #[cfg(target_os = "macos")]
    {
        let anchor = lock(&app.state::<AppState>().popover).anchor;
        place_popover(&win, anchor);
    }
    #[cfg(not(target_os = "macos"))]
    if !win.is_visible().unwrap_or(false) {
        let _ = win.center();
    }
    let _ = win.show();
    let _ = win.unminimize();
    let _ = win.set_focus();
    let _ = app.emit("popover-shown", ());
}

/// Centers the popover under the tray icon, kept inside the screen. Without
/// an anchor (opened from the menu) it goes to the top-right corner.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn place_popover(win: &WebviewWindow, anchor: Option<(f64, f64, f64, f64)>) {
    let monitors = win.available_monitors().unwrap_or_default();
    let probe = anchor.map(|(x, y, w, _)| (x + w / 2.0, y));
    let monitor = probe
        .and_then(|(px, py)| {
            monitors.iter().find(|m| {
                let (p, s) = (m.position(), m.size());
                px >= p.x as f64
                    && px < p.x as f64 + s.width as f64
                    && py >= p.y as f64 - 2.0
                    && py < p.y as f64 + s.height as f64
            })
        })
        .cloned()
        .or_else(|| win.current_monitor().ok().flatten())
        .or_else(|| win.primary_monitor().ok().flatten());
    let Some(m) = monitor else { return };
    let scale = m.scale_factor();
    let (mx, my) = (m.position().x as f64, m.position().y as f64);
    let mw = m.size().width as f64;
    let width = POPOVER_WIDTH * scale;
    let margin = 8.0 * scale;
    let (center_x, top) = match anchor {
        Some((x, y, w, h)) => (x + w / 2.0, y + h + 4.0 * scale),
        None => (mx + mw - width / 2.0 - margin, my + 32.0 * scale),
    };
    let left = (center_x - width / 2.0).clamp(mx + margin, (mx + mw - width - margin).max(mx + margin));
    let _ = win.set_position(PhysicalPosition::new(left.round() as i32, top.round() as i32));
}

/// Watches Claude Code's files so the tray follows logins made elsewhere
/// (`/login` in a session, another tool), finishes pending sign-ins and keeps
/// the active account's saved token fresh.
fn spawn_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last_fp = live::fingerprint();
        let mut tick: u64 = 0;
        loop {
            std::thread::sleep(Duration::from_secs(2));
            tick += 1;
            let st = app.state::<AppState>();
            let fp = live::fingerprint();
            let files_changed = fp != last_fp;
            last_fp = fp;

            let mut added: Option<String> = None;
            let mut sync_error = None;
            {
                let mut core = lock(&st.core);
                if core.pending_login.is_some() {
                    match core.poll_login() {
                        Ok(Some(id)) => added = core.label_of(&id),
                        Ok(None) => {}
                        Err(e) => sync_error = Some(e),
                    }
                } else if tick % 15 == 0 {
                    // Every 30s. Errors here are transient; retried next tick.
                    let _ = core.sync_active(true);
                }
            }

            // Claude Code rewrites ~/.claude.json often; only tell the UI
            // when the account picture actually changed.
            let tray_changed = (files_changed || added.is_some()) && tray::refresh(&app);
            if tray_changed || added.is_some() {
                let _ = app.emit("state-changed", ());
            }
            if added.is_some() {
                // The UI opens the new account in rename mode.
                show_popover(&app);
            }
            if let Some(e) = sync_error {
                notice(&app, "error", e);
            }
        }
    });
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            core: Mutex::new(Core::new()),
            popover: Mutex::new(Popover::default()),
            tray_model: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            save_current,
            switch_account,
            rename_account,
            remove_account,
            add_account,
            reopen_terminal,
            cancel_login,
            clear_highlight,
            set_launch_at_login,
            set_show_label,
            set_shell_integration,
            account_menu,
            hide_window,
            quit_app,
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            // Pick up a token Claude Code refreshed while we were not running.
            {
                let st = app.state::<AppState>();
                let _ = lock(&st.core).sync_active(false);
            }
            {
                let st = app.state::<AppState>();
                lock(&st.core).refresh_sessions();
            }
            shell::refresh();
            tray::create(app.handle())?;
            spawn_watcher(app.handle().clone());

            // Linux has no click-to-open tray, so greet first-time users.
            #[cfg(not(target_os = "macos"))]
            {
                let st = app.state::<AppState>();
                let empty = lock(&st.core).store.data.profiles.is_empty();
                if empty {
                    show_popover(app.handle());
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(false) if cfg!(target_os = "macos") => {
                let _ = window.hide();
                let st = window.app_handle().state::<AppState>();
                lock(&st.popover).last_hidden = Some(Instant::now());
            }
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = window.hide();
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("failed to start Claude Switch");

    app.run(|_app, event| {
        // Keep running in the tray when the window is gone.
        if let RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() {
                api.prevent_exit();
            }
        }
    });
}
