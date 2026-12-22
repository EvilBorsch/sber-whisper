mod accessibility;
mod paste;
mod permissions;
mod sidecar;
#[cfg(target_os = "macos")]
mod tray_menu;

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use chrono::Local;
use sber_whisper_core::{
    parse_settings_json, validate_settings, AppSettings, DictationMachine, InputTriggerController,
    MachineEffect, RuntimeStatus,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg(not(target_os = "macos"))]
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use accessibility::{AccessibilityStatus, TriggerStatePayload};
use sidecar::{
    cancel_current_command, cleanup_sidecar, ensure_sidecar_running, is_sidecar_running,
    list_devices_command, send_sidecar_command, sidecar_config_command, start_recording_command,
    stop_and_transcribe_command, SidecarProcess,
};

const SETTINGS_FILE_NAME: &str = "app_settings.json";
const APP_LOG_NAME: &str = "app.log";
const LOG_ROTATE_SIZE_BYTES: u64 = 2 * 1024 * 1024;
#[cfg(not(target_os = "macos"))]
const TRAY_ICON: tauri::image::Image<'_> = tauri::include_image!("./icons/32x32.png");
#[cfg(target_os = "macos")]
const TRAY_ICON_TEMPLATE: tauri::image::Image<'_> =
    tauri::include_image!("./icons/tray-template.png");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

pub(crate) struct SharedState {
    pub(crate) settings: Mutex<AppSettings>,
    pub(crate) sidecar: Mutex<Option<SidecarProcess>>,
    pub(crate) machine: Mutex<DictationMachine>,
    pub(crate) trigger_controller: Mutex<InputTriggerController>,
    pub(crate) device_waiters: Mutex<Vec<mpsc::Sender<Vec<AudioDevice>>>>,
    pub(crate) clipboard: Mutex<Option<arboard::Clipboard>>,
    pub(crate) trigger_visible: AtomicBool,
    pub(crate) accessibility_stop: Mutex<Option<mpsc::Sender<()>>>,
    pub(crate) accessibility_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    pub(crate) shutdown: AtomicBool,
}

impl SharedState {
    fn new(settings: AppSettings) -> Self {
        let mut controller = InputTriggerController::new(std::process::id());
        controller.update_config(
            settings.input_trigger_enabled,
            &settings.input_trigger_ignored_apps,
        );
        Self {
            settings: Mutex::new(settings),
            sidecar: Mutex::new(None),
            machine: Mutex::new(DictationMachine::new()),
            trigger_controller: Mutex::new(controller),
            device_waiters: Mutex::new(Vec::new()),
            clipboard: Mutex::new(None),
            trigger_visible: AtomicBool::new(false),
            accessibility_stop: Mutex::new(None),
            accessibility_thread: Mutex::new(None),
            shutdown: AtomicBool::new(false),
        }
    }
}

fn app_config_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("failed to resolve app config dir: {e}"))?;
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create app config dir: {e}"))?;
    Ok(dir)
}

pub(crate) fn logs_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app_config_dir(app)?.join("logs");
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create logs dir: {e}"))?;
    Ok(dir)
}

fn ensure_log_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = logs_dir(app)?;
    let path = dir.join(APP_LOG_NAME);
    if let Ok(metadata) = fs::metadata(&path) {
        if metadata.len() > LOG_ROTATE_SIZE_BYTES {
            let rotated = dir.join("app.log.1");
            let _ = fs::remove_file(&rotated);
            fs::rename(&path, rotated).map_err(|e| format!("failed to rotate app log: {e}"))?;
        }
    }
    Ok(path)
}

pub(crate) fn log_line(app: &AppHandle, line: &str) {
    if let Ok(path) = ensure_log_file(app) {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
            let _ = writeln!(f, "[{ts}] {line}");
        }
    }
}

fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app_config_dir(app)?.join(SETTINGS_FILE_NAME))
}

fn load_settings_from_disk(app: &AppHandle) -> AppSettings {
    let Ok(path) = settings_path(app) else {
        return AppSettings::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return AppSettings::default();
    };
    parse_settings_json(&raw)
}

fn save_settings_to_disk(app: &AppHandle, settings: &AppSettings) -> Result<(), String> {
    let path = settings_path(app)?;
    let file = File::create(path).map_err(|e| format!("failed to create settings file: {e}"))?;
    serde_json::to_writer_pretty(file, settings)
        .map_err(|e| format!("failed to write settings file: {e}"))?;
    Ok(())
}

fn apply_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    if enabled {
        app.autolaunch()
            .enable()
            .map_err(|e| format!("failed to enable auto-launch: {e}"))?;
    } else if let Err(e) = app.autolaunch().disable() {
        // Некоторые платформы возвращают "not found", если автозапуск уже отключён.
        let msg = e.to_string();
        if msg.contains("os error 2") {
            log_line(
                app,
                &format!("auto-launch entry already absent, continuing: {msg}"),
            );
        } else {
            return Err(format!("failed to disable auto-launch: {e}"));
        }
    }
    Ok(())
}

fn parse_shortcut(hotkey: &str) -> Result<Shortcut, String> {
    hotkey
        .parse::<Shortcut>()
        .map_err(|e| format!("invalid hotkey '{hotkey}': {e}"))
}

fn register_shortcut(app: &AppHandle, hotkey: &str) -> Result<(), String> {
    let shortcut = parse_shortcut(hotkey)?;
    let manager = app.global_shortcut();
    manager
        .unregister_all()
        .map_err(|e| format!("failed to unregister shortcuts: {e}"))?;
    manager
        .register(shortcut)
        .map_err(|e| format!("failed to register shortcut: {e}"))?;
    Ok(())
}

pub(crate) fn emit_asr_event(app: &AppHandle, payload: &Value) {
    if payload.get("event") == Some(&Value::String("error".to_string())) {
        show_popup(app);
    }
    let _ = app.emit("asr_event", payload.clone());
}

fn popup_window<R: Runtime>(app: &AppHandle<R>) -> Result<WebviewWindow<R>, String> {
    app.get_webview_window("popup")
        .ok_or_else(|| "popup window not found".to_string())
}

fn trigger_window<R: Runtime>(app: &AppHandle<R>) -> Result<WebviewWindow<R>, String> {
    app.get_webview_window("trigger")
        .ok_or_else(|| "trigger window not found".to_string())
}

fn settings_window<R: Runtime>(app: &AppHandle<R>) -> Result<WebviewWindow<R>, String> {
    app.get_webview_window("settings")
        .ok_or_else(|| "settings window not found".to_string())
}

// Ставит пилюлю по центру внизу рабочей области (над Dock / панелью задач).
fn position_popup<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let popup = popup_window(app)?;
    let monitor = popup
        .current_monitor()
        .map_err(|e| format!("failed to read monitor: {e}"))?
        .ok_or_else(|| "no monitor found".to_string())?;

    let scale = monitor.scale_factor();
    let work_area = monitor.work_area();
    let popup_size = popup
        .outer_size()
        .map_err(|e| format!("failed to read popup size: {e}"))?;

    let x =
        work_area.position.x as f64 + (work_area.size.width as f64 - popup_size.width as f64) / 2.0;
    let y = work_area.position.y as f64 + work_area.size.height as f64
        - popup_size.height as f64
        - 12.0 * scale;

    popup
        .set_position(tauri::Position::Logical(tauri::LogicalPosition::new(
            x / scale,
            y / scale,
        )))
        .map_err(|e| format!("failed to set popup position: {e}"))?;

    Ok(())
}

pub fn show_popup(app: &AppHandle) {
    if let Ok(popup) = popup_window(app) {
        if let Err(e) = position_popup(app) {
            log_line(app, &format!("popup positioning error: {e}"));
        }

        // После сна/suspension WebView2 на Windows может держать страницу скрытой даже при visible контроллере.
        // Сброс false -> true восстанавливает отрисовку без перехвата фокуса.
        #[cfg(target_os = "windows")]
        {
            let webview: &tauri::Webview = popup.as_ref();
            if let Err(e) = webview.hide() {
                log_line(app, &format!("popup webview visibility reset error: {e}"));
            }
        }

        if let Err(e) = popup.show() {
            log_line(app, &format!("popup show error: {e}"));
        }

        #[cfg(target_os = "windows")]
        {
            let webview: &tauri::Webview = popup.as_ref();
            if let Err(e) = webview.show() {
                log_line(app, &format!("popup webview show error: {e}"));
            }
        }
    }
}

pub fn hide_popup_inner(app: &AppHandle) -> Result<(), String> {
    let popup = popup_window(app)?;
    #[cfg(target_os = "windows")]
    {
        let webview: &tauri::Webview = popup.as_ref();
        if let Err(e) = webview.hide() {
            log_line(app, &format!("popup webview hide error: {e}"));
        }
    }
    popup
        .hide()
        .map_err(|e| format!("failed to hide popup: {e}"))?;
    Ok(())
}

fn current_trigger_mode(app: &AppHandle) -> &'static str {
    let shared = app.state::<SharedState>();
    let phase = shared
        .machine
        .lock()
        .map(|m| m.phase)
        .unwrap_or(sber_whisper_core::DictationPhase::Idle);
    match phase {
        sber_whisper_core::DictationPhase::Idle => "idle",
        sber_whisper_core::DictationPhase::Starting
        | sber_whisper_core::DictationPhase::Recording => "recording",
        sber_whisper_core::DictationPhase::Transcribing => "transcribing",
    }
}

pub(crate) fn show_trigger_window(app: &AppHandle, x: i32, y: i32, app_name: &str) {
    if let Ok(trigger) = trigger_window(app) {
        let was_visible = trigger.is_visible().unwrap_or(false);
        #[cfg(target_os = "windows")]
        let pos = tauri::Position::Physical(tauri::PhysicalPosition::new(x, y));
        #[cfg(not(target_os = "windows"))]
        let pos = tauri::Position::Logical(tauri::LogicalPosition::new(x as f64, y as f64));
        let _ = trigger.set_position(pos);

        if !was_visible {
            #[cfg(target_os = "windows")]
            {
                let webview: &tauri::Webview = trigger.as_ref();
                let _ = webview.hide();
            }
            let _ = trigger.show();
            #[cfg(target_os = "windows")]
            {
                let webview: &tauri::Webview = trigger.as_ref();
                let _ = webview.show();
            }
        }

        app.state::<SharedState>()
            .trigger_visible
            .store(true, Ordering::SeqCst);

        accessibility::emit_trigger_state(
            app,
            &TriggerStatePayload {
                visible: true,
                mode: current_trigger_mode(app).to_string(),
                app_name: app_name.to_string(),
                x,
                y,
            },
        );
    }
}

pub(crate) fn hide_trigger_window(app: &AppHandle) {
    if let Ok(trigger) = trigger_window(app) {
        #[cfg(target_os = "windows")]
        {
            let webview: &tauri::Webview = trigger.as_ref();
            let _ = webview.hide();
        }
        let _ = trigger.hide();
    }
    app.state::<SharedState>()
        .trigger_visible
        .store(false, Ordering::SeqCst);
    accessibility::emit_trigger_state(
        app,
        &TriggerStatePayload {
            visible: false,
            mode: "idle".to_string(),
            app_name: String::new(),
            x: 0,
            y: 0,
        },
    );
}

fn execute_effects(app: &AppHandle, effects: Vec<MachineEffect>) {
    let input_device = {
        let shared = app.state::<SharedState>();
        let device = shared
            .settings
            .lock()
            .ok()
            .and_then(|s| s.input_device.clone());
        device
    };

    for effect in effects {
        match effect {
            MachineEffect::ShowPopup => show_popup(app),
            MachineEffect::HideTrigger => hide_trigger_window(app),
            MachineEffect::EmitAsrEvent(payload) => emit_asr_event(app, &payload),
            MachineEffect::SendStartRecording { session_id } => {
                let cmd = start_recording_command(session_id, input_device.as_deref());
                send_command_with_recovery(app, Some(session_id), cmd);
            }
            MachineEffect::SendStopAndTranscribe { session_id } => {
                send_command_with_recovery(
                    app,
                    Some(session_id),
                    stop_and_transcribe_command(session_id),
                );
            }
            MachineEffect::SendCancel { session_id } => {
                let shared = app.state::<SharedState>();
                if is_sidecar_running(&shared) {
                    if let Err(err) = send_sidecar_command(app, cancel_current_command(session_id))
                    {
                        // Не сбрасываем стейт-машину, чтобы не сломать следующую SendStartRecording.
                        log_line(app, &format!("sidecar cancel command failed: {err}"));
                    }
                }
            }
            MachineEffect::InsertTranscript { session_id, text } => {
                let app_handle = app.clone();
                std::thread::spawn(move || {
                    paste::insert_transcript(&app_handle, session_id, &text);
                });
            }
        }
    }
}

fn send_command_with_recovery(app: &AppHandle, session_id: Option<u64>, payload: Value) {
    if let Err(err) = send_sidecar_command(app, payload) {
        log_line(app, &format!("sidecar command failed: {err}"));
        let effects = {
            let shared = app.state::<SharedState>();
            let next = match shared.machine.lock() {
                Ok(mut m) => m.on_command_failed(session_id, err),
                Err(_) => vec![MachineEffect::EmitAsrEvent(json!({
                    "event": "error",
                    "message": err,
                }))],
            };
            next
        };
        execute_effects(app, effects);
    }
}

pub(crate) fn handle_sidecar_event(app: &AppHandle, payload: Value) {
    if payload.get("event").and_then(Value::as_str) == Some("devices_list") {
        let devices = payload
            .get("devices")
            .and_then(|v| serde_json::from_value::<Vec<AudioDevice>>(v.clone()).ok())
            .unwrap_or_default();
        let waiters = {
            let shared = app.state::<SharedState>();
            let taken = match shared.device_waiters.lock() {
                Ok(mut guard) => std::mem::take(&mut *guard),
                Err(_) => Vec::new(),
            };
            taken
        };
        for tx in waiters {
            let _ = tx.send(devices.clone());
        }
    }

    let effects = {
        let shared = app.state::<SharedState>();
        let next = match shared.machine.lock() {
            Ok(mut m) => m.on_sidecar_event(&payload),
            Err(_) => vec![MachineEffect::EmitAsrEvent(payload)],
        };
        next
    };
    execute_effects(app, effects);
}

pub(crate) fn handle_sidecar_disconnected(app: &AppHandle) {
    let effects = {
        let shared = app.state::<SharedState>();
        let next = match shared.machine.lock() {
            Ok(mut m) => m.on_sidecar_disconnected(),
            Err(_) => Vec::new(),
        };
        next
    };
    execute_effects(app, effects);
}

fn handle_hotkey_toggle(app: &AppHandle) {
    let effects = {
        let shared = app.state::<SharedState>();
        let next = match shared.machine.lock() {
            Ok(mut m) => m.on_toggle(),
            Err(_) => Vec::new(),
        };
        next
    };
    execute_effects(app, effects);
}

#[tauri::command]
fn get_settings(app: AppHandle) -> Result<AppSettings, String> {
    let shared = app.state::<SharedState>();
    let settings = shared
        .settings
        .lock()
        .map_err(|_| "failed to lock settings mutex".to_string())?;
    Ok(settings.clone())
}

#[tauri::command]
fn save_settings(app: AppHandle, settings: AppSettings) -> Result<AppSettings, String> {
    validate_settings(&settings)?;
    parse_shortcut(settings.hotkey.trim())?;

    let shared = app.state::<SharedState>();
    let prev_hotkey = shared
        .settings
        .lock()
        .map_err(|_| "failed to lock settings mutex".to_string())?
        .hotkey
        .clone();

    if let Err(err) = register_shortcut(&app, settings.hotkey.trim()) {
        if let Err(restore_err) = register_shortcut(&app, prev_hotkey.trim()) {
            log_line(
                &app,
                &format!("failed to restore previous shortcut '{prev_hotkey}': {restore_err}"),
            );
        }
        return Err(err);
    }

    if let Err(err) = apply_autostart(&app, settings.auto_launch) {
        let _ = register_shortcut(&app, prev_hotkey.trim());
        return Err(err);
    }

    if let Err(err) = save_settings_to_disk(&app, &settings) {
        let _ = register_shortcut(&app, prev_hotkey.trim());
        return Err(err);
    }

    {
        let mut guard = shared
            .settings
            .lock()
            .map_err(|_| "failed to lock settings mutex".to_string())?;
        *guard = settings.clone();
    }
    if let Ok(mut ctrl) = shared.trigger_controller.lock() {
        ctrl.update_config(
            settings.input_trigger_enabled,
            &settings.input_trigger_ignored_apps,
        );
    }
    if !settings.input_trigger_enabled {
        hide_trigger_window(&app);
    }

    let _ = app.emit("settings_updated", settings.clone());
    send_command_with_recovery(&app, None, sidecar_config_command(&settings));

    log_line(&app, "settings updated");
    Ok(settings)
}

#[tauri::command]
fn hide_popup(app: AppHandle) -> Result<(), String> {
    hide_popup_inner(&app)
}

pub(crate) fn show_settings_window(app: &AppHandle) -> Result<(), String> {
    let settings = settings_window(app)?;
    settings
        .show()
        .map_err(|e| format!("failed to show settings: {e}"))?;
    settings
        .set_focus()
        .map_err(|e| format!("failed to focus settings: {e}"))?;
    accessibility::activate_application();
    Ok(())
}

#[tauri::command]
fn open_settings_window(app: AppHandle) -> Result<(), String> {
    show_settings_window(&app)
}

#[tauri::command]
fn hide_settings_window(app: AppHandle) -> Result<(), String> {
    let settings = settings_window(&app)?;
    settings
        .hide()
        .map_err(|e| format!("failed to hide settings: {e}"))?;
    Ok(())
}

#[tauri::command]
fn cancel_current(app: AppHandle) {
    let effects = {
        let shared = app.state::<SharedState>();
        let next = match shared.machine.lock() {
            Ok(mut m) => m.on_cancel(),
            Err(_) => Vec::new(),
        };
        next
    };
    execute_effects(&app, effects);
}

#[tauri::command]
fn toggle_dictation(app: AppHandle) {
    handle_hotkey_toggle(&app);
}

#[tauri::command]
fn start_dictation_from_trigger(app: AppHandle) {
    let effects = {
        let shared = app.state::<SharedState>();
        let next = match shared.machine.lock() {
            Ok(mut m) => m.on_start_from_trigger(),
            Err(_) => Vec::new(),
        };
        next
    };
    execute_effects(&app, effects);
}

#[tauri::command]
fn dismiss_input_trigger(app: AppHandle) {
    let shared = app.state::<SharedState>();
    if let Ok(mut ctrl) = shared.trigger_controller.lock() {
        ctrl.dismiss_current();
    }
    hide_trigger_window(&app);
}

#[tauri::command]
async fn list_audio_devices(app: AppHandle) -> Result<Vec<AudioDevice>, String> {
    let (tx, rx) = mpsc::channel();
    {
        let shared = app.state::<SharedState>();
        if let Ok(mut waiters) = shared.device_waiters.lock() {
            waiters.push(tx);
        };
    }

    send_sidecar_command(&app, list_devices_command())?;

    // Ждём ответ devices_list от sidecar на пуле блокирующих потоков, не блокируя UI.
    let devices = tauri::async_runtime::spawn_blocking(move || {
        rx.recv_timeout(Duration::from_secs(3)).unwrap_or_default()
    })
    .await
    .map_err(|e| format!("failed to await audio devices: {e}"))?;

    Ok(devices)
}

#[tauri::command]
async fn get_accessibility_status() -> Result<AccessibilityStatus, String> {
    tauri::async_runtime::spawn_blocking(accessibility::check_accessibility_status)
        .await
        .map_err(|e| format!("failed to check accessibility status: {e}"))
}

#[tauri::command]
fn open_accessibility_settings() -> Result<(), String> {
    accessibility::open_accessibility_settings()
}

#[tauri::command]
async fn get_permissions_status() -> Result<permissions::PermissionsStatus, String> {
    tauri::async_runtime::spawn_blocking(permissions::check_permissions_status)
        .await
        .map_err(|e| format!("failed to check permissions status: {e}"))
}

#[tauri::command]
fn open_microphone_settings() -> Result<(), String> {
    permissions::open_microphone_settings()
}

#[tauri::command]
fn get_runtime_status(app: AppHandle) -> RuntimeStatus {
    let shared = app.state::<SharedState>();
    let running = is_sidecar_running(&shared);
    shared
        .machine
        .lock()
        .map(|m| m.runtime_status(running))
        .unwrap_or_else(|_| DictationMachine::new().runtime_status(running))
}

fn init_sidecar(app: &AppHandle) {
    let shared = app.state::<SharedState>();
    if let Err(e) = ensure_sidecar_running(app, &shared) {
        log_line(app, &format!("failed to start sidecar at setup: {e}"));
        emit_asr_event(app, &json!({ "event": "error", "message": e }));
    }
}

fn build_tray(app: &AppHandle) -> Result<(), String> {
    let builder = TrayIconBuilder::new().tooltip("Sber Whisper");

    #[cfg(not(target_os = "macos"))]
    let builder = {
        let settings_item = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)
            .map_err(|e| format!("failed to create settings menu item: {e}"))?;
        let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)
            .map_err(|e| format!("failed to create quit menu item: {e}"))?;
        let menu = Menu::with_items(app, &[&settings_item, &quit_item])
            .map_err(|e| format!("failed to create tray menu: {e}"))?;

        builder
            .icon(TRAY_ICON.clone())
            .menu(&menu)
            .show_menu_on_left_click(true)
            .on_menu_event(|app, event| match event.id.as_ref() {
                "settings" => {
                    let _ = open_settings_window(app.clone());
                }
                "quit" => {
                    app.exit(0);
                }
                _ => {}
            })
    };

    // На macOS левый клик открывает окно с проверкой доступов, правый — нативное меню.
    #[cfg(target_os = "macos")]
    let builder = builder
        .icon(TRAY_ICON_TEMPLATE.clone())
        .icon_as_template(true)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let tauri::tray::TrayIconEvent::Click {
                button,
                button_state: tauri::tray::MouseButtonState::Up,
                ..
            } = event
            {
                match button {
                    tauri::tray::MouseButton::Left => {
                        let _ = open_settings_window(tray.app_handle().clone());
                    }
                    tauri::tray::MouseButton::Right => tray_menu::show_context_menu(),
                    _ => {}
                }
            }
        });

    let tray = builder
        .build(app)
        .map_err(|e| format!("failed to create tray icon: {e}"))?;

    #[cfg(target_os = "macos")]
    if let Ok(Some(status_item)) = tray.with_inner_tray_icon(|inner| {
        inner
            .ns_status_item()
            .map(|item| &*item as *const _ as usize)
    }) {
        tray_menu::init(app, status_item);
    }

    // Tauri удаляет значок и может завершить приложение при освобождении дескриптора.
    std::mem::forget(tray);

    Ok(())
}

fn setup_windows(app: &AppHandle) {
    if let Err(e) = hide_popup_inner(app) {
        log_line(app, &format!("popup initial hide error: {e}"));
    }
    if let Ok(popup) = popup_window(app) {
        let _ = popup.set_always_on_top(true);
        accessibility::configure_non_activating_window(&popup);
    }

    if let Ok(trigger) = trigger_window(app) {
        let _ = trigger.hide();
        let _ = trigger.set_always_on_top(true);
        accessibility::configure_non_activating_window(&trigger);
    }

    if let Ok(settings) = settings_window(app) {
        let _ = settings.hide();
    }
}

fn setup_app(app: &AppHandle) -> Result<(), String> {
    let settings = load_settings_from_disk(app);
    let _ = save_settings_to_disk(app, &settings);

    let shared = app.state::<SharedState>();
    {
        let mut guard = shared
            .settings
            .lock()
            .map_err(|_| "failed to lock settings mutex".to_string())?;
        *guard = settings.clone();
    }
    if let Ok(mut ctrl) = shared.trigger_controller.lock() {
        ctrl.update_config(
            settings.input_trigger_enabled,
            &settings.input_trigger_ignored_apps,
        );
    }

    setup_windows(app);
    build_tray(app)?;
    validate_settings(&settings)?;
    if let Err(e) = register_shortcut(app, settings.hotkey.trim()) {
        log_line(app, &format!("shortcut registration failed at setup: {e}"));
        emit_asr_event(
            app,
            &json!({
                "event": "error",
                "message": format!("Failed to register global hotkey '{}': {e}", settings.hotkey),
            }),
        );
    }
    if let Err(e) = apply_autostart(app, settings.auto_launch) {
        log_line(app, &format!("auto-launch setup failed at setup: {e}"));
    }

    init_sidecar(app);
    accessibility::start_monitor(app.clone());

    // Автозапуск передаёт --silent; ручной запуск на macOS сразу открывает окно с проверкой доступов.
    #[cfg(target_os = "macos")]
    if !std::env::args().any(|arg| arg == "--silent") {
        if let Err(e) = open_settings_window(app.clone()) {
            log_line(app, &format!("failed to open settings window at launch: {e}"));
        }
    }

    log_line(app, "application setup complete");

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut app = tauri::Builder::default()
        .manage(SharedState::new(AppSettings::default()))
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        handle_hotkey_toggle(app);
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--silent"]),
        ))
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            setup_app(app.handle()).map_err(|e| -> Box<dyn std::error::Error> {
                Box::new(std::io::Error::other(e))
            })?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            hide_popup,
            open_settings_window,
            hide_settings_window,
            cancel_current,
            toggle_dictation,
            start_dictation_from_trigger,
            dismiss_input_trigger,
            list_audio_devices,
            get_accessibility_status,
            open_accessibility_settings,
            get_permissions_status,
            open_microphone_settings,
            get_runtime_status,
        ])
        .on_window_event(|window, event| {
            if matches!(window.label(), "popup" | "trigger" | "settings") {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                    if window.label() == "trigger" {
                        window
                            .app_handle()
                            .state::<SharedState>()
                            .trigger_visible
                            .store(false, Ordering::SeqCst);
                    }
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("failed to build tauri app");

    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);

    app.run(|app, event| match event {
        tauri::RunEvent::ExitRequested { .. } => {
            cleanup_sidecar(app);
            accessibility::cleanup_accessibility(app);
        }
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => {
            let _ = open_settings_window(app.clone());
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::parse_shortcut;
    use sber_whisper_core::AppSettings;

    #[test]
    fn settings_default_timeout_is_ten() {
        let settings = AppSettings::default();
        assert_eq!(settings.popup_timeout_sec, 10);
    }

    #[test]
    fn settings_default_keepalive_is_five_minutes() {
        let settings = AppSettings::default();
        assert_eq!(settings.model_keepalive_min, 5);
    }

    #[test]
    fn parses_valid_hotkey() {
        let parsed = parse_shortcut("Ctrl+G");
        assert!(parsed.is_ok());
    }

    #[test]
    fn rejects_invalid_hotkey() {
        let parsed = parse_shortcut("not-a-hotkey");
        assert!(parsed.is_err());
    }
}
