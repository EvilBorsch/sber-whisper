use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use sber_whisper_core::{is_check_due, InstallMoment};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

use crate::i18n::tr;
use crate::{log_line, sidecar::stop_sidecar, tray, SharedState};

const TICK: Duration = Duration::from_secs(60);
const STARTUP_DELAY: Duration = Duration::from_secs(15);
// За это время распознанный текст успевает вставиться в поле.
const DICTATION_SETTLE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum UpdatePhase {
    Idle,
    Checking,
    UpToDate,
    Manual,
    Available,
    Downloading,
    Ready,
    Installing,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateStatus {
    phase: UpdatePhase,
    current_version: String,
    new_version: Option<String>,
    message: Option<String>,
}

#[derive(Default)]
struct Pending {
    phase: Option<UpdatePhase>,
    update: Option<Update>,
    package: Option<Vec<u8>>,
    message: Option<String>,
    last_check: Option<SystemTime>,
}

#[derive(Default)]
pub(crate) struct UpdateState {
    pending: Mutex<Pending>,
    // Проверку, загрузку и установку выполняем строго по одной.
    work: Mutex<()>,
}

fn status(app: &AppHandle) -> UpdateStatus {
    let state = app.state::<UpdateState>();
    let pending = state.pending.lock().unwrap_or_else(|e| e.into_inner());
    UpdateStatus {
        phase: pending.phase.unwrap_or(UpdatePhase::Idle),
        current_version: app.package_info().version.to_string(),
        new_version: pending.update.as_ref().map(|u| u.version.clone()),
        message: pending.message.clone(),
    }
}

fn change(app: &AppHandle, apply: impl FnOnce(&mut Pending)) {
    {
        let state = app.state::<UpdateState>();
        let mut pending = state.pending.lock().unwrap_or_else(|e| e.into_inner());
        apply(&mut pending);
    }
    let _ = app.emit("update_status", status(app));
    tray::refresh(app);
}

pub(crate) fn available_version(app: &AppHandle) -> Option<String> {
    app.state::<UpdateState>()
        .pending
        .lock()
        .ok()?
        .update
        .as_ref()
        .map(|update| update.version.clone())
}

fn check(app: &AppHandle) -> Result<Option<Update>, Error> {
    let app_handle = app.clone();
    let updater = app
        .updater_builder()
        // Установщик Windows завершает процесс сам и не сможет заменить файлы работающего sidecar.
        .on_before_exit(move || stop_sidecar(&app_handle))
        .build()?;
    match tauri::async_runtime::block_on(updater.check()) {
        // Для этой ОС новую версию ещё не собрали: манифеста нет, и это не ошибка.
        Err(Error::ReleaseNotFound) => Ok(None),
        other => other,
    }
}

fn check_and_store(app: &AppHandle) -> Result<(), Error> {
    // Плагин умеет заменить только AppImage, а репозитория для deb нет.
    if cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_none() {
        change(app, |p| {
            p.phase = Some(UpdatePhase::Manual);
            p.last_check = Some(SystemTime::now());
        });
        return Ok(());
    }
    change(app, |p| {
        p.phase = Some(UpdatePhase::Checking);
        p.message = None;
    });
    let update = check(app)?;
    change(app, |p| {
        let already_downloaded = p.package.is_some()
            && p.update.as_ref().map(|u| &u.version) == update.as_ref().map(|u| &u.version);
        if !already_downloaded {
            p.package = None;
        }
        p.phase = Some(match (&update, already_downloaded) {
            (None, _) => UpdatePhase::UpToDate,
            (Some(_), true) => UpdatePhase::Ready,
            (Some(_), false) => UpdatePhase::Available,
        });
        p.update = update;
        p.last_check = Some(SystemTime::now());
    });
    Ok(())
}

fn download(app: &AppHandle) -> Result<(), Error> {
    let state = app.state::<UpdateState>();
    let update = {
        let pending = state.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending.package.is_some() {
            return Ok(());
        }
        pending.update.clone()
    };
    let Some(update) = update else {
        return Ok(());
    };
    change(app, |p| p.phase = Some(UpdatePhase::Downloading));
    // Плагин проверяет подпись пакета до того, как вернуть его содержимое.
    let package = tauri::async_runtime::block_on(update.download(|_, _| {}, || {}))
        .inspect_err(|_| forget_update(app))?;
    log_line(app, &format!("update {} downloaded", update.version));
    change(app, |p| {
        p.package = Some(package);
        p.phase = Some(UpdatePhase::Ready);
    });
    Ok(())
}

// После неудачи ждём следующей плановой проверки, иначе фоновый цикл повторял бы её каждую минуту.
fn forget_update(app: &AppHandle) {
    change(app, |p| p.update = None);
}

fn wait_for_dictation_end(app: &AppHandle) {
    let shared = app.state::<SharedState>();
    let mut idle_since = Instant::now();
    while idle_since.elapsed() < DICTATION_SETTLE {
        thread::sleep(Duration::from_millis(100));
        if shared.machine.lock().is_ok_and(|m| m.is_active()) {
            idle_since = Instant::now();
        }
    }
}

fn install(app: &AppHandle) -> Result<(), Error> {
    wait_for_dictation_end(app);
    let ready = {
        let state = app.state::<UpdateState>();
        let mut pending = state.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.package.take().zip(pending.update.clone())
    };
    let Some((package, update)) = ready else {
        return Ok(());
    };
    log_line(app, &format!("installing update {}", update.version));
    change(app, |p| p.phase = Some(UpdatePhase::Installing));
    update
        .install(package)
        .inspect_err(|_| forget_update(app))?;
    // Пока файлы заменялись, пользователь мог начать новую диктовку.
    wait_for_dictation_end(app);
    relaunch(app);
    Ok(())
}

#[cfg(target_os = "macos")]
fn relaunch(app: &AppHandle) {
    use std::os::unix::process::CommandExt;

    // Новую копию запускает система, а не мы: иначе macOS приписала бы её доступы завершившемуся процессу.
    let bundle = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.ancestors().nth(3).map(|path| path.to_path_buf()));
    let Some(bundle) = bundle else {
        return;
    };
    let script = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; open "$2" --args --silent"#;
    // Приложение, запущенное при входе в систему, launchd завершает вместе со всей группой процессов.
    let spawned = std::process::Command::new("/bin/sh")
        .args(["-c", script, "relaunch"])
        .arg(std::process::id().to_string())
        .arg(bundle)
        .process_group(0)
        .spawn();
    match spawned {
        Ok(_) => app.exit(0),
        Err(e) => log_line(app, &format!("failed to schedule relaunch: {e}")),
    }
}

#[cfg(not(target_os = "macos"))]
fn relaunch(app: &AppHandle) {
    app.request_restart();
}

fn run_exclusive(app: &AppHandle, work: impl FnOnce() -> Result<(), Error>) {
    let state = app.state::<UpdateState>();
    let _guard = state.work.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(e) = work() {
        log_line(app, &format!("update failed: {e}"));
        change(app, |p| {
            p.phase = Some(UpdatePhase::Failed);
            p.message = Some(
                match e {
                    Error::Reqwest(_) | Error::Network(_) => tr(
                        "Не удалось связаться с GitHub. Проверьте интернет.",
                        "Could not reach GitHub. Check your connection.",
                    ),
                    _ => tr(
                        "Не удалось обновиться. Подробности в журнале app.log.",
                        "Update failed. See app.log for details.",
                    ),
                }
                .to_string(),
            );
            p.last_check = Some(SystemTime::now());
        });
    }
}

fn install_moment(app: &AppHandle) -> InstallMoment {
    let shared = app.state::<SharedState>();
    let moment = InstallMoment {
        auto_update: shared.settings.lock().is_ok_and(|s| s.auto_update),
        dictation_active: shared.machine.lock().is_ok_and(|m| m.is_active()),
        settings_open: app
            .get_webview_window("settings")
            .is_some_and(|w| w.is_visible().unwrap_or(false)),
        last_dictation: shared.last_dictation.lock().ok().and_then(|at| *at),
    };
    moment
}

pub(crate) fn start_background_updates(app: &AppHandle) {
    // Копия из `tauri dev` запущена не из пакета, заменять в ней нечего.
    if tauri::is_dev() {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(STARTUP_DELAY);
        loop {
            let last_check = {
                let state = app.state::<UpdateState>();
                let pending = state.pending.lock().unwrap_or_else(|e| e.into_inner());
                pending.last_check
            };
            if is_check_due(last_check, SystemTime::now()) {
                run_exclusive(&app, || check_and_store(&app));
            }
            if install_moment(&app).auto_update && available_version(&app).is_some() {
                run_exclusive(&app, || download(&app));
            }
            if install_moment(&app).is_quiet(SystemTime::now()) {
                run_exclusive(&app, || install(&app));
            }
            thread::sleep(TICK);
        }
    });
}

pub(crate) fn install_in_background(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        run_exclusive(&app, || {
            download(&app)?;
            install(&app)
        });
    });
}

#[tauri::command]
pub fn get_update_status(app: AppHandle) -> UpdateStatus {
    status(&app)
}

#[tauri::command]
pub fn check_for_updates(app: AppHandle) {
    thread::spawn(move || run_exclusive(&app, || check_and_store(&app)));
}

#[tauri::command]
pub fn install_update(app: AppHandle) {
    install_in_background(&app);
}
