//! The status bar item. On macOS a left click opens the popover and a right
//! click shows the native menu. Linux tray hosts only show menus, so the menu
//! carries the full switcher there.

use crate::switcher::TrayModel;
use crate::{lock, AppState};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Wry};

pub const TRAY_ID: &str = "main";

fn model(app: &AppHandle) -> TrayModel {
    let st = app.state::<AppState>();
    let focus = lock(&st.focus).clone();
    let core = lock(&st.core);
    core.tray_model(focus.as_ref())
}

fn build_menu(app: &AppHandle, m: &TrayModel) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::new(app)?;
    let none = None::<&str>;

    if m.pending {
        menu.append(&MenuItem::with_id(app, "noop", "Waiting for sign-in…", false, none)?)?;
        menu.append(&MenuItem::with_id(app, "cancel", "Cancel Sign-in", true, none)?)?;
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    } else if let Some(email) = &m.unsaved_email {
        menu.append(&MenuItem::with_id(app, "noop", format!("Signed in as {email}"), false, none)?)?;
        menu.append(&MenuItem::with_id(app, "open", "Save This Account…", true, none)?)?;
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }

    if m.items.is_empty() {
        menu.append(&MenuItem::with_id(app, "noop", "No saved accounts", false, none)?)?;
    }
    for item in &m.items {
        let text = if item.in_terminal {
            format!("{}  ·  {}  —  this terminal", item.label, item.email)
        } else {
            format!("{}  ·  {}", item.label, item.email)
        };
        menu.append(&CheckMenuItem::with_id(
            app,
            format!("acct:{}", item.id),
            text,
            true,
            item.active,
            none,
        )?)?;
    }

    menu.append(&PredefinedMenuItem::separator(app)?)?;
    if !m.pending {
        menu.append(&MenuItem::with_id(app, "add", "Add Account…", true, none)?)?;
    }
    menu.append(&MenuItem::with_id(app, "open", "Open Claude Switch", true, none)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit Claude Switch", true, Some("CmdOrCtrl+Q"))?)?;
    Ok(menu)
}

fn apply_title(app: &AppHandle, m: &TrayModel) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    let show = {
        let st = app.state::<AppState>();
        let core = lock(&st.core);
        core.store.data.settings.show_label_in_tray
    };
    let _ = tray.set_title(if show { m.title.as_deref() } else { None });
    let _ = tray.set_tooltip(Some(&m.tooltip));
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let m = model(app);
    let menu = build_menu(app, &m)?;

    #[cfg(target_os = "macos")]
    let icon = Image::from_bytes(include_bytes!("../icons/tray-template.png"))?;
    #[cfg(not(target_os = "macos"))]
    let icon = Image::from_bytes(include_bytes!("../icons/tray-color.png"))?;

    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .menu(&menu)
        .tooltip(&m.tooltip)
        .on_menu_event(|app, event| crate::on_menu(app, event.id().as_ref()));

    #[cfg(target_os = "macos")]
    let builder = builder
        .icon_as_template(true)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                crate::toggle_popover(tray.app_handle(), Some(rect));
            }
        });

    builder.build(app)?;
    apply_title(app, &m);
    *lock(&app.state::<AppState>().tray_model) = Some(m);
    Ok(())
}

/// Rebuilds the menu and title when what they show has changed. Returns
/// whether anything changed.
pub fn refresh(app: &AppHandle) -> bool {
    let m = model(app);
    let st = app.state::<AppState>();
    {
        let mut last = lock(&st.tray_model);
        if last.as_ref() == Some(&m) {
            return false;
        }
        *last = Some(m.clone());
    }
    force_refresh(app, &m);
    true
}

/// Rebuilds unconditionally (after a menu click toggled a check mark, or a
/// setting changed).
pub fn force_refresh(app: &AppHandle, m: &TrayModel) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if let Ok(menu) = build_menu(app, m) {
            let _ = tray.set_menu(Some(menu));
        }
    }
    apply_title(app, m);
}

pub fn refresh_now(app: &AppHandle) {
    let m = model(app);
    *lock(&app.state::<AppState>().tray_model) = Some(m.clone());
    force_refresh(app, &m);
}
