use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager, Wry};

use crate::i18n::{is_russian, tr};
use crate::{log_line, paste, show_settings_window, updates, SharedState};

#[cfg(not(target_os = "macos"))]
const ICON: tauri::image::Image<'_> = tauri::include_image!("./icons/32x32.png");
#[cfg(target_os = "macos")]
const ICON: tauri::image::Image<'_> = tauri::include_image!("./icons/tray-template.png");

const RECENT_PREFIX: &str = "recent-";

#[derive(Clone, PartialEq)]
struct TrayModel {
    dictating: bool,
    hotkey: String,
    recent: Vec<String>,
    update_version: Option<String>,
    hide_in_app: Option<String>,
}

pub(crate) struct Tray {
    icon: TrayIcon,
    model: TrayModel,
}

impl TrayModel {
    fn collect(app: &AppHandle) -> Self {
        let shared = app.state::<SharedState>();
        let settings = shared
            .settings
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        let last_app = shared.button.lock().ok().and_then(|b| b.last_app.clone());
        Self {
            dictating: shared.machine.lock().is_ok_and(|m| m.is_active()),
            hotkey: settings.hotkey.clone(),
            recent: shared
                .recent
                .lock()
                .map(|recent| recent.menu_labels())
                .unwrap_or_default(),
            update_version: updates::available_version(app),
            hide_in_app: last_app.filter(|name| {
                !name.is_empty()
                    && settings.input_trigger_enabled
                    && !settings.input_trigger_ignored_apps.contains(name)
            }),
        }
    }

    fn build_menu(&self, app: &AppHandle) -> tauri::Result<Menu<Wry>> {
        let toggle = MenuItemBuilder::with_id(
            "toggle",
            if self.dictating {
                tr("Завершить диктовку", "Finish Dictation")
            } else {
                tr("Начать диктовку", "Start Dictation")
            },
        )
        .accelerator(&self.hotkey)
        .build(app)?;

        let mut menu = MenuBuilder::new(app).item(&toggle).separator();
        if !self.recent.is_empty() {
            let title =
                MenuItemBuilder::new(tr("Скопировать недавнюю диктовку", "Copy Recent Dictation"))
                    .enabled(false)
                    .build(app)?;
            menu = menu.item(&title);
            for (index, label) in self.recent.iter().enumerate() {
                menu = menu.text(format!("{RECENT_PREFIX}{index}"), label);
            }
            menu = menu.separator();
        }
        if let Some(name) = &self.hide_in_app {
            let label = if is_russian() {
                format!("Не показывать кнопку в «{name}»")
            } else {
                format!("Hide Mic Button in “{name}”")
            };
            menu = menu.text("hide-in-app", label);
        }
        if let Some(version) = &self.update_version {
            let label = if is_russian() {
                format!("Обновить до {version}")
            } else {
                format!("Update to {version}")
            };
            menu = menu.text("update", label);
        }
        menu.text("settings", tr("Настройки…", "Settings…"))
            .text("quit", tr("Завершить Sber Whisper", "Quit Sber Whisper"))
            .build()
    }
}

pub(crate) fn build(app: &AppHandle) -> Result<(), String> {
    let model = TrayModel::collect(app);
    let menu = model
        .build_menu(app)
        .map_err(|e| format!("failed to build tray menu: {e}"))?;

    let builder = TrayIconBuilder::new()
        .tooltip("Sber Whisper")
        .icon(ICON.clone())
        .menu(&menu)
        .on_menu_event(|app, event| on_menu_event(app, event.id.as_ref()));

    // На macOS левый клик открывает окно, правый — меню.
    #[cfg(target_os = "macos")]
    let builder = builder
        .icon_as_template(true)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = show_settings_window(tray.app_handle());
            }
        });

    let icon = builder
        .build(app)
        .map_err(|e| format!("failed to create tray icon: {e}"))?;
    // Значок исчезает вместе с последней ссылкой на него, поэтому храним его в состоянии приложения.
    if let Ok(mut tray) = app.state::<SharedState>().tray.lock() {
        *tray = Some(Tray { icon, model });
    }
    Ok(())
}

// Пересобирает меню, только если его содержимое действительно изменилось.
pub(crate) fn refresh(app: &AppHandle) {
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let app = &app_handle;
        let model = TrayModel::collect(app);
        let shared = app.state::<SharedState>();
        let Ok(mut guard) = shared.tray.lock() else {
            return;
        };
        let Some(tray) = guard.as_mut().filter(|tray| tray.model != model) else {
            return;
        };
        let updated = model
            .build_menu(app)
            .and_then(|menu| tray.icon.set_menu(Some(menu)));
        match updated {
            Ok(()) => tray.model = model,
            Err(e) => log_line(app, &format!("tray menu update failed: {e}")),
        }
    });
}

fn on_menu_event(app: &AppHandle, id: &str) {
    match id {
        "toggle" => crate::handle_hotkey_toggle(app),
        "hide-in-app" => hide_button_in_last_app(app),
        "update" => updates::install_in_background(app),
        "settings" => {
            let _ = show_settings_window(app);
        }
        "quit" => app.exit(0),
        _ => {
            let shared = app.state::<SharedState>();
            let text = id
                .strip_prefix(RECENT_PREFIX)
                .and_then(|index| index.parse().ok())
                .and_then(|index| shared.recent.lock().ok()?.get(index).map(String::from));
            if let Some(text) = text {
                if let Err(e) = paste::copy_to_clipboard(app, &text) {
                    log_line(app, &format!("failed to copy recent dictation: {e}"));
                }
            }
        }
    }
}

fn hide_button_in_last_app(app: &AppHandle) {
    let shared = app.state::<SharedState>();
    let last_app = shared.button.lock().ok().and_then(|b| b.last_app.clone());
    let current = shared.settings.lock().ok().map(|s| s.clone());
    let Some((name, mut settings)) = last_app.zip(current) else {
        return;
    };
    settings.input_trigger_ignored_apps.push(name);
    if let Err(e) = crate::apply_settings(app, settings) {
        log_line(app, &format!("failed to hide mic button in app: {e}"));
    }
}
