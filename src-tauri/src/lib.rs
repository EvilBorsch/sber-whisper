mod accessibility;
mod i18n;
mod overlay;
mod paste;
mod permissions;
mod sidecar;
mod tray;
mod updates;

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use chrono::Local;
use sber_whisper_core::{
    parse_settings_json, validate_settings, AppSettings, DictationMachine, InputTriggerController,
    MachineEffect, RecentTranscripts, RuntimeStatus, TriggerDecision,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Shortcut, ShortcutState};

use i18n::{is_russian, tr};
use overlay::TriggerStatePayload;
pub use overlay::{hide_popup_inner, show_popup};
use permissions::Permission;
use sidecar::{
    cancel_current_command, cleanup_sidecar, ensure_sidecar_running, is_sidecar_running,
    list_devices_command, send_sidecar_command, sidecar_config_command, start_recording_command,
    stop_and_transcribe_command, SidecarProcess,
};

const SETTINGS_FILE_NAME: &str = "app_settings.json";
const APP_LOG_NAME: &str = "app.log";
const LOG_ROTATE_SIZE_BYTES: u64 = 2 * 1024 * 1024;
// Столько кнопка показывает итог диктовки, прежде чем снова реагировать на набор текста.
const RESULT_HOLD: Duration = Duration::from_millis(900);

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
    pub(crate) button: Mutex<overlay::ButtonState>,
    pub(crate) tray: Mutex<Option<tray::Tray>>,
    pub(crate) recent: Mutex<RecentTranscripts>,
    pub(crate) last_dictation: Mutex<Option<SystemTime>>,
    // true, пока Esc перехвачен для отмены диктовки. Главный поток этот замок не берёт.
    cancel_shortcut_active: Mutex<bool>,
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
            button: Mutex::default(),
            tray: Mutex::new(None),
            recent: Mutex::default(),
            last_dictation: Mutex::new(None),
            cancel_shortcut_active: Mutex::new(false),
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

// Esc отменяет диктовку, а в остальное время остаётся обычной клавишей.
fn sync_cancel_shortcut(app: &AppHandle) {
    let app = app.clone();
    // Плагин ждёт ответа главного потока, поэтому регистрируем в отдельном.
    std::thread::spawn(move || {
        let shared = app.state::<SharedState>();
        let Ok(mut active) = shared.cancel_shortcut_active.lock() else {
            return;
        };
        let dictating = shared.machine.lock().is_ok_and(|m| m.is_active());
        if *active == dictating {
            return;
        }
        let escape = Shortcut::new(None, Code::Escape);
        let manager = app.global_shortcut();
        let result = if dictating {
            manager.register(escape)
        } else {
            manager.unregister(escape)
        };
        match result {
            Ok(()) => *active = dictating,
            Err(e) => log_line(&app, &format!("Esc shortcut update failed: {e}")),
        }
    });
}

fn handle_shortcut(app: &AppHandle, shortcut: Shortcut) {
    let hotkey = {
        let shared = app.state::<SharedState>();
        let hotkey = shared.settings.lock().map(|s| s.hotkey.clone());
        hotkey.unwrap_or_default()
    };
    if parse_shortcut(&hotkey) == Ok(shortcut) {
        handle_hotkey_toggle(app);
    } else {
        advance(app, DictationMachine::on_cancel);
    }
}

pub(crate) fn emit_asr_event(app: &AppHandle, payload: &Value) {
    match payload.get("event").and_then(Value::as_str) {
        Some("error") => show_popup(app),
        Some("final_transcript" | "text_inserted") => {
            let shared = app.state::<SharedState>();
            if let Ok(mut ctrl) = shared.trigger_controller.lock() {
                ctrl.hold(Instant::now() + RESULT_HOLD);
            };
        }
        _ => {}
    }
    let _ = app.emit("asr_event", payload.clone());
}

fn settings_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    app.get_webview_window("settings")
        .ok_or_else(|| "settings window not found".to_string())
}

// Единственное место, где меняется состояние диктовки: вслед за фазой обновляются кнопка, Esc и меню.
fn advance(app: &AppHandle, step: impl FnOnce(&mut DictationMachine) -> Vec<MachineEffect>) {
    let shared = app.state::<SharedState>();
    let (effects, phase_changed) = {
        let mut machine = shared.machine.lock().unwrap_or_else(|e| e.into_inner());
        let before = machine.phase;
        let effects = step(&mut machine);
        (effects, machine.phase != before)
    };
    if phase_changed {
        overlay::refresh_button(app);
        sync_cancel_shortcut(app);
        tray::refresh(app);
    }
    execute_effects(app, effects);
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
            MachineEffect::HideTrigger => overlay::place_button(app, TriggerDecision::Hide),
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
                {
                    let shared = app.state::<SharedState>();
                    if let Ok(mut recent) = shared.recent.lock() {
                        recent.push(&text);
                    }
                    if let Ok(mut last_dictation) = shared.last_dictation.lock() {
                        *last_dictation = Some(SystemTime::now());
                    };
                }
                tray::refresh(app);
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
        advance(app, |m| m.on_command_failed(session_id, err));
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

    advance(app, |m| m.on_sidecar_event(&payload));
}

pub(crate) fn handle_sidecar_disconnected(app: &AppHandle) {
    advance(app, DictationMachine::on_sidecar_disconnected);
}

pub(crate) fn handle_hotkey_toggle(app: &AppHandle) {
    advance(app, DictationMachine::on_toggle);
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
    apply_settings(&app, settings)
}

pub(crate) fn apply_settings(
    app: &AppHandle,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    validate_settings(&settings)?;
    let shortcut = parse_shortcut(&settings.hotkey)?;

    let shared = app.state::<SharedState>();
    let previous = shared
        .settings
        .lock()
        .map_err(|_| "failed to lock settings mutex".to_string())?
        .clone();

    // Новое сочетание занимаем до того, как отпустить прежнее: при отказе пользователь не останется без клавиши.
    let shortcuts = app.global_shortcut();
    let previous_shortcut = parse_shortcut(&previous.hotkey);
    let hotkey_changed = previous_shortcut.as_ref() != Ok(&shortcut);
    if !shortcuts.is_registered(shortcut) {
        if let Err(e) = shortcuts.register(shortcut) {
            log_line(app, &format!("failed to register shortcut: {e}"));
            // Прежнее сочетание могло быть занято ещё при запуске. Остальные настройки это менять не мешает.
            if hotkey_changed {
                return Err(tr(
                    "Это сочетание уже занято другим приложением",
                    "This shortcut is already used by another app",
                )
                .to_string());
            }
        }
    }

    let auto_launch_changed = settings.auto_launch != previous.auto_launch;
    let stored = if auto_launch_changed {
        apply_autostart(app, settings.auto_launch)
    } else {
        Ok(())
    }
    .and_then(|()| save_settings_to_disk(app, &settings));
    if let Err(e) = stored {
        if hotkey_changed {
            let _ = shortcuts.unregister(shortcut);
        }
        if auto_launch_changed {
            let _ = apply_autostart(app, previous.auto_launch);
        }
        return Err(e);
    }

    if hotkey_changed {
        let released =
            previous_shortcut.and_then(|old| shortcuts.unregister(old).map_err(|e| e.to_string()));
        if let Err(e) = released {
            log_line(app, &format!("previous shortcut was not released: {e}"));
        }
    }

    if let Ok(mut guard) = shared.settings.lock() {
        *guard = settings.clone();
    }
    if let Ok(mut ctrl) = shared.trigger_controller.lock() {
        ctrl.update_config(
            settings.input_trigger_enabled,
            &settings.input_trigger_ignored_apps,
        );
    }

    let _ = app.emit("settings_updated", settings.clone());
    tray::refresh(app);
    let sidecar_config = sidecar_config_command(&settings);
    if sidecar_config != sidecar_config_command(&previous) {
        send_command_with_recovery(app, None, sidecar_config);
    }

    log_line(app, "settings updated");
    Ok(settings)
}

#[tauri::command]
fn get_language() -> &'static str {
    if is_russian() {
        "ru"
    } else {
        "en"
    }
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
    advance(&app, DictationMachine::on_cancel);
}

#[tauri::command]
fn toggle_dictation(app: AppHandle) {
    handle_hotkey_toggle(&app);
}

#[tauri::command]
fn press_mic_button(app: AppHandle) {
    // Кнопку могли убрать, пока клик шёл сюда: тогда ход диктовки покажет плашка.
    if overlay::is_button_placed(&app) {
        advance(&app, DictationMachine::on_button_press);
    } else {
        handle_hotkey_toggle(&app);
    }
}

#[tauri::command]
fn get_trigger_state(app: AppHandle) -> TriggerStatePayload {
    overlay::trigger_state(&app)
}

#[tauri::command]
fn dismiss_input_trigger(app: AppHandle) {
    let shared = app.state::<SharedState>();
    if let Ok(mut ctrl) = shared.trigger_controller.lock() {
        ctrl.dismiss_current();
    }
    overlay::place_button(&app, TriggerDecision::Hide);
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
async fn get_permissions_status() -> Result<permissions::PermissionsStatus, String> {
    tauri::async_runtime::spawn_blocking(permissions::check_permissions_status)
        .await
        .map_err(|e| format!("failed to check permissions status: {e}"))
}

#[tauri::command]
fn request_permission(permission: Permission) -> Result<(), String> {
    permission.request()
}

#[tauri::command]
async fn reset_permission(app: AppHandle, permission: Permission) -> Result<(), String> {
    log_line(&app, &format!("resetting permission {permission:?}"));
    permission.reset(&app.config().identifier)?;
    permission.request()
}

#[tauri::command]
fn reveal_app() -> Result<(), String> {
    permissions::reveal_app()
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
        emit_asr_event(
            app,
            &json!({ "event": "error", "code": "service", "message": e }),
        );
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

    overlay::setup(app);
    // Окно без смены размера полноэкранный рабочий стол растягивает как картинку.
    #[cfg(target_os = "linux")]
    settings_window(app)?
        .set_resizable(true)
        .map_err(|e| e.to_string())?;
    tray::build(app)?;
    let registered = parse_shortcut(&settings.hotkey).and_then(|shortcut| {
        app.global_shortcut()
            .register(shortcut)
            .map_err(|e| e.to_string())
    });
    if let Err(e) = registered {
        log_line(app, &format!("shortcut registration failed at setup: {e}"));
        emit_asr_event(
            app,
            &json!({
                "event": "error",
                "message": if is_russian() {
                    format!("Сочетание {} занято другим приложением. Выберите другое в настройках.", settings.hotkey)
                } else {
                    format!("{} is used by another app. Choose another shortcut in Settings.", settings.hotkey)
                },
            }),
        );
    }
    if let Err(e) = apply_autostart(app, settings.auto_launch) {
        log_line(app, &format!("auto-launch setup failed at setup: {e}"));
    }

    init_sidecar(app);
    // Координаты полей на Wayland отсчитываются от окна, а не от экрана: кнопку ставить некуда.
    #[cfg(target_os = "linux")]
    let fields_have_place = !paste::is_wayland_session();
    #[cfg(not(target_os = "linux"))]
    let fields_have_place = true;
    if fields_have_place {
        accessibility::start_monitor(app.clone());
    }
    updates::start_background_updates(app);

    // На macOS в окне проверяются доступы, а на Linux значка в трее может и не быть.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    handle_launch(app, std::env::args());

    log_line(app, "application setup complete");

    Ok(())
}

// Автозапуск передаёт --silent, сочетание клавиш рабочего стола — --toggle: на Wayland приложение не может занять своё.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn handle_launch(app: &AppHandle, args: impl IntoIterator<Item = String>) {
    let args: Vec<String> = args.into_iter().collect();
    if args.iter().any(|arg| arg == "--toggle") {
        handle_hotkey_toggle(app);
    } else if !args.iter().any(|arg| arg == "--silent") {
        if let Err(e) = show_settings_window(app) {
            log_line(app, &format!("failed to open settings at launch: {e}"));
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Повторный запуск передаёт свои аргументы уже работающему приложению.
    #[cfg(target_os = "linux")]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
        let app_handle = app.clone();
        let _ = app.run_on_main_thread(move || handle_launch(&app_handle, args));
    }));

    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut app = builder
        .manage(SharedState::new(AppSettings::default()))
        .manage(updates::UpdateState::default())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        // На Linux обработчик занимает поток, которого ждёт регистрация Esc,
                        // поэтому сразу отпускаем его: иначе приложение зависло бы.
                        let (app_handle, shortcut) = (app.clone(), *shortcut);
                        let _ =
                            app.run_on_main_thread(move || handle_shortcut(&app_handle, shortcut));
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--silent"]),
        ))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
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
            press_mic_button,
            get_trigger_state,
            dismiss_input_trigger,
            list_audio_devices,
            get_language,
            get_permissions_status,
            request_permission,
            reset_permission,
            reveal_app,
            get_runtime_status,
            updates::get_update_status,
            updates::check_for_updates,
            updates::install_update,
        ])
        .on_window_event(|window, event| {
            if matches!(window.label(), "popup" | "trigger" | "settings") {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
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
