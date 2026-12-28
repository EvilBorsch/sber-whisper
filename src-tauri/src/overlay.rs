use sber_whisper_core::{ButtonAnchor, DictationPhase, ScreenRect, TriggerDecision, BUTTON_SIZE};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow};

use crate::{accessibility, log_line, tray, SharedState};

// Ширина окна кнопки во время диктовки; те же размеры капсулы заданы в trigger.css.
const RECORDING_WIDTH: i32 = 124;
const TRANSCRIBING_WIDTH: i32 = 60;
pub(crate) const POPUP_BOTTOM_GAP: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ButtonMode {
    Idle,
    Recording,
    Transcribing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ButtonView {
    frame: ScreenRect,
    mode: ButtonMode,
    // Капсула выросла влево от круга: её содержимое прижимается к правому краю.
    grows_left: bool,
}

#[derive(Serialize, Clone)]
pub(crate) struct TriggerStatePayload {
    visible: bool,
    mode: ButtonMode,
    grows_left: bool,
}

#[derive(Default)]
pub(crate) struct ButtonState {
    placement: Option<(ButtonAnchor, f64)>,
    shown: Option<ButtonView>,
    // Последнее приложение с кнопкой: для пункта меню «Не показывать кнопку в …».
    pub(crate) last_app: Option<String>,
}

fn window<R: Runtime>(app: &AppHandle<R>, label: &str) -> Result<WebviewWindow<R>, String> {
    app.get_webview_window(label)
        .ok_or_else(|| format!("{label} window not found"))
}

// После сна/suspension WebView2 на Windows может держать страницу скрытой даже при visible контроллере.
// Сброс false -> true восстанавливает отрисовку без перехвата фокуса.
fn show_overlay<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<()> {
    #[cfg(target_os = "windows")]
    {
        let webview: &tauri::Webview<R> = window.as_ref();
        webview.hide()?;
        window.show()?;
        webview.show()
    }
    #[cfg(not(target_os = "windows"))]
    window.show()
}

fn hide_overlay<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<()> {
    #[cfg(target_os = "windows")]
    {
        let webview: &tauri::Webview<R> = window.as_ref();
        webview.hide()?;
    }
    window.hide()
}

// Ставит плашку по центру внизу того экрана, на котором сейчас работает пользователь.
fn position_popup(app: &AppHandle) -> Result<(), String> {
    let popup = window(app, "popup")?;
    let primary = app.primary_monitor().ok().flatten();
    // На macOS положение мыши умножено на масштаб главного экрана, а границы экранов заданы в точках.
    let cursor_scale = match &primary {
        Some(primary) if cfg!(target_os = "macos") => primary.scale_factor(),
        _ => 1.0,
    };
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|cursor| {
            app.monitor_from_point(cursor.x / cursor_scale, cursor.y / cursor_scale)
                .ok()
                .flatten()
        })
        .or(primary)
        .ok_or_else(|| "no monitor found".to_string())?;

    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    // У ещё не показанного окна Linux сообщает нулевой размер, поэтому берём его из настроек окна.
    let size = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "popup")
        .ok_or_else(|| "popup window is not configured".to_string())?;
    let x = area.position.x as f64 + (area.size.width as f64 - size.width * scale) / 2.0;
    let y =
        area.position.y as f64 + area.size.height as f64 - (size.height + POPUP_BOTTOM_GAP) * scale;

    // Tauri пересчитал бы координаты по масштабу экрана, где плашка была раньше, поэтому задаём их
    // в единицах системы: на macOS это точки, на Windows и Linux пиксели.
    let position: tauri::Position = if cfg!(target_os = "macos") {
        tauri::LogicalPosition::new(x / scale, y / scale).into()
    } else {
        tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32).into()
    };
    popup
        .set_position(position)
        .map_err(|e| format!("failed to set popup position: {e}"))
}

pub fn show_popup(app: &AppHandle) {
    if let Err(e) = position_popup(app) {
        log_line(app, &format!("popup positioning error: {e}"));
    }
    let shown = window(app, "popup").and_then(|w| show_overlay(&w).map_err(|e| e.to_string()));
    if let Err(e) = shown {
        log_line(app, &format!("popup show error: {e}"));
    }
}

pub fn hide_popup_inner(app: &AppHandle) -> Result<(), String> {
    hide_overlay(&window(app, "popup")?).map_err(|e| format!("failed to hide popup: {e}"))
}

pub(crate) fn is_button_placed(app: &AppHandle) -> bool {
    let shared = app.state::<SharedState>();
    let placed = shared.button.lock().is_ok_and(|b| b.placement.is_some());
    placed
}

pub(crate) fn place_button(app: &AppHandle, decision: TriggerDecision) {
    let shared = app.state::<SharedState>();
    // Пока монитор опрашивал поле, кнопку могли нажать: теперь она показывает запись и должна остаться на месте.
    if shared
        .machine
        .lock()
        .is_ok_and(|m| m.is_active() && m.started_from_button)
    {
        return;
    }
    let mut app_changed = false;
    if let Ok(mut button) = shared.button.lock() {
        button.placement = match decision {
            TriggerDecision::Show {
                anchor,
                scale,
                app_name,
            } => {
                app_changed = button.last_app.as_ref() != Some(&app_name);
                button.last_app = Some(app_name);
                Some((anchor, scale))
            }
            TriggerDecision::Hide => None,
        };
    }
    refresh_button(app);
    if app_changed {
        tray::refresh(app);
    }
}

// Приводит окно кнопки к текущему месту и фазе диктовки.
pub(crate) fn refresh_button(app: &AppHandle) {
    let shared = app.state::<SharedState>();
    let mode = match shared.machine.lock() {
        Ok(m) if m.started_from_button => match m.phase {
            DictationPhase::Idle => ButtonMode::Idle,
            DictationPhase::Starting | DictationPhase::Recording => ButtonMode::Recording,
            DictationPhase::Transcribing => ButtonMode::Transcribing,
        },
        _ => ButtonMode::Idle,
    };
    let mut button = shared.button.lock().unwrap_or_else(|e| e.into_inner());
    let next = button.placement.map(|(anchor, scale)| {
        let width = match mode {
            ButtonMode::Idle => BUTTON_SIZE,
            ButtonMode::Recording => RECORDING_WIDTH,
            ButtonMode::Transcribing => TRANSCRIBING_WIDTH,
        };
        let scaled = |value: i32| (value as f64 * scale).round() as i32;
        let frame = anchor.frame(scaled(width), scaled(BUTTON_SIZE));
        let idle_frame = anchor.frame(scaled(BUTTON_SIZE), scaled(BUTTON_SIZE));
        ButtonView {
            frame,
            mode,
            grows_left: frame.x < idle_frame.x,
        }
    });
    if button.shown == next {
        return;
    }
    button.shown = next;
    drop(button);

    // Задачи разных потоков могут выполниться не по порядку, поэтому каждая берёт последнее состояние, а не своё.
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Err(e) = apply_button_view(&app_handle) {
            log_line(&app_handle, &format!("mic button update failed: {e}"));
        }
    });
}

fn shown_view(app: &AppHandle) -> Option<ButtonView> {
    let shared = app.state::<SharedState>();
    let button = shared.button.lock().unwrap_or_else(|e| e.into_inner());
    button.shown
}

pub(crate) fn trigger_state(app: &AppHandle) -> TriggerStatePayload {
    let view = shown_view(app);
    TriggerStatePayload {
        visible: view.is_some(),
        mode: view.map_or(ButtonMode::Idle, |v| v.mode),
        grows_left: view.is_some_and(|v| v.grows_left),
    }
}

fn apply_button_view(app: &AppHandle) -> Result<(), String> {
    let trigger = window(app, "trigger")?;
    let view = shown_view(app);
    if let Some(view) = view {
        accessibility::set_window_frame(&trigger, view.frame);
        if !trigger.is_visible().unwrap_or(false) {
            show_overlay(&trigger).map_err(|e| e.to_string())?;
        }
    } else {
        hide_overlay(&trigger).map_err(|e| e.to_string())?;
    }
    app.emit("trigger_state", trigger_state(app))
        .map_err(|e| e.to_string())
}

pub(crate) fn setup(app: &AppHandle) {
    for label in ["popup", "trigger"] {
        let Ok(overlay) = window(app, label) else {
            continue;
        };
        let _ = hide_overlay(&overlay);
        accessibility::configure_non_activating_window(&overlay);
    }
}
