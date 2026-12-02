//! Notification-area icon: the only way to quit, since the island has no
//! window frame.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Wry};

use crate::i18n::tr;

const QUIT: &str = "quit";
const SETTINGS: &str = "settings";
const UPDATE: &str = "update";
const WIDGETS: &str = "widgets";
const DOCK: &str = "dock";

/// The menu's items, renamed when the language changes or an update is found.
struct Items {
    settings: MenuItem<Wry>,
    widgets: MenuItem<Wry>,
    dock: MenuItem<Wry>,
    update: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

pub fn create(app: &tauri::App) -> tauri::Result<()> {
    let settings = MenuItem::with_id(app, SETTINGS, "", true, None::<&str>)?;
    let widgets = MenuItem::with_id(app, WIDGETS, "", true, None::<&str>)?;
    let dock = MenuItem::with_id(app, DOCK, "", true, None::<&str>)?;
    let update = MenuItem::with_id(app, UPDATE, "", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT, "", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&settings, &dock, &widgets, &update, &quit])?;
    app.manage(Items {
        settings,
        widgets,
        dock,
        update,
        quit,
    });
    refresh(app.handle());
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Ultimate Notch")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| {
            if event.id() == SETTINGS {
                crate::settings::open_window(app);
            } else if event.id() == DOCK {
                crate::dock::toggle(app);
            } else if event.id() == WIDGETS {
                crate::desk::toggle(app);
            } else if event.id() == UPDATE {
                crate::updates::tray_clicked(app);
            } else if event.id() == QUIT {
                log::info!("quit requested from the tray");
                app.exit(0);
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Sets the menu's texts: in the current language, the update item naming
/// the version found if there is one.
pub fn refresh(app: &AppHandle) {
    let Some(items) = app.try_state::<Items>() else {
        return;
    };
    let _ = items.settings.set_text(tr("Réglages…", "Settings…"));
    let w = crate::settings::get().widgets;
    let _ = items.widgets.set_enabled(!w.desk.is_empty());
    let _ = items.widgets.set_text(if w.desk_hidden {
        tr("Afficher les widgets du bureau", "Show desktop widgets")
    } else {
        tr("Masquer les widgets du bureau", "Hide desktop widgets")
    });
    let _ = items.dock.set_text(if w.dock {
        tr("Utiliser la barre des tâches de Windows", "Use Windows' taskbar")
    } else {
        tr("Utiliser le Dock", "Use the Dock")
    });
    let _ = items.quit.set_text(tr("Quitter Ultimate Notch", "Quit Ultimate Notch"));
    let update = match crate::updates::available() {
        Some(version) => format!(
            "{} {version}",
            tr("Installer la mise à jour", "Install update")
        ),
        None => tr("Rechercher des mises à jour", "Check for updates").to_owned(),
    };
    let _ = items.update.set_text(update);
}
