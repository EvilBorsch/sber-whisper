use std::io::{BufRead, BufReader, Write};
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::Ordering;

use sber_whisper_core::AppSettings;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::{emit_asr_event, log_line, logs_dir, SharedState};

pub struct SidecarProcess {
    pub(crate) pid: u32,
    child: Child,
    stdin: ChildStdin,
}

pub fn sidecar_config_command(settings: &AppSettings) -> Value {
    json!({
        "command": "set_config",
        "config": {
            "language_mode": settings.language_mode,
            "popup_timeout_sec": settings.popup_timeout_sec,
            "model_keepalive_min": settings.model_keepalive_min,
            "model_variant": settings.model_variant,
            "quantization": settings.quantization,
            "clean_fillers": settings.clean_fillers,
            "input_device": settings.input_device,
        }
    })
}

pub fn start_recording_command(session_id: u64, input_device: Option<&str>) -> Value {
    let mut payload = json!({
        "command": "start_recording",
        "session_id": session_id,
    });
    if let Some(device) = input_device {
        payload["device"] = Value::String(device.to_string());
    }
    payload
}

pub fn stop_and_transcribe_command(session_id: u64) -> Value {
    json!({
        "command": "stop_and_transcribe",
        "session_id": session_id,
    })
}

pub fn cancel_current_command(session_id: u64) -> Value {
    json!({
        "command": "cancel_current",
        "session_id": session_id,
    })
}

pub fn list_devices_command() -> Value {
    json!({ "command": "list_devices" })
}

fn find_python_script(app: &AppHandle) -> Result<PathBuf, String> {
    let mut checked: Vec<PathBuf> = Vec::new();
    let mut candidates: Vec<PathBuf> = vec![
        PathBuf::from("python").join("asr_service.py"),
        PathBuf::from("_up_").join("python").join("asr_service.py"),
        PathBuf::from("..").join("python").join("asr_service.py"),
        PathBuf::from("..")
            .join("_up_")
            .join("python")
            .join("asr_service.py"),
        PathBuf::from("..")
            .join("..")
            .join("python")
            .join("asr_service.py"),
    ];

    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("python").join("asr_service.py"));
        candidates.push(cwd.join("_up_").join("python").join("asr_service.py"));
        candidates.push(cwd.join("..").join("python").join("asr_service.py"));
        candidates.push(
            cwd.join("..")
                .join("_up_")
                .join("python")
                .join("asr_service.py"),
        );
    }

    if let Ok(exe_path) = std::env::current_exe() {
        for base in exe_path.ancestors().take(7) {
            candidates.push(base.join("python").join("asr_service.py"));
            candidates.push(base.join("_up_").join("python").join("asr_service.py"));
            candidates.push(base.join("..").join("python").join("asr_service.py"));
            candidates.push(
                base.join("..")
                    .join("_up_")
                    .join("python")
                    .join("asr_service.py"),
            );
        }
    }

    if let Ok(resource_dir) = app.path().resource_dir() {
        candidates.push(resource_dir.join("python").join("asr_service.py"));
        candidates.push(
            resource_dir
                .join("_up_")
                .join("python")
                .join("asr_service.py"),
        );
        candidates.push(resource_dir.join("asr_service.py"));
    }

    for path in candidates {
        checked.push(path.clone());
        if path.exists() {
            return Ok(path);
        }
    }

    Err(format!(
        "python/asr_service.py not found (checked {} paths)",
        checked.len()
    ))
}

fn sidecar_binary_name() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "sber-whisper-sidecar.exe"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "sber-whisper-sidecar"
    }
}

fn find_sidecar_binary(app: &AppHandle) -> Result<PathBuf, String> {
    let binary = sidecar_binary_name();
    let mut checked: Vec<PathBuf> = Vec::new();
    let mut candidates: Vec<PathBuf> = vec![
        PathBuf::from("python")
            .join("dist")
            .join("sber-whisper-sidecar")
            .join(binary),
        PathBuf::from("_up_")
            .join("python")
            .join("dist")
            .join("sber-whisper-sidecar")
            .join(binary),
        PathBuf::from("..")
            .join("python")
            .join("dist")
            .join("sber-whisper-sidecar")
            .join(binary),
        PathBuf::from("..")
            .join("_up_")
            .join("python")
            .join("dist")
            .join("sber-whisper-sidecar")
            .join(binary),
        PathBuf::from("..")
            .join("..")
            .join("python")
            .join("dist")
            .join("sber-whisper-sidecar")
            .join(binary),
    ];

    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(
            cwd.join("python")
                .join("dist")
                .join("sber-whisper-sidecar")
                .join(binary),
        );
        candidates.push(
            cwd.join("_up_")
                .join("python")
                .join("dist")
                .join("sber-whisper-sidecar")
                .join(binary),
        );
    }

    if let Ok(resource_dir) = app.path().resource_dir() {
        candidates.push(
            resource_dir
                .join("python")
                .join("dist")
                .join("sber-whisper-sidecar")
                .join(binary),
        );
        candidates.push(
            resource_dir
                .join("_up_")
                .join("python")
                .join("dist")
                .join("sber-whisper-sidecar")
                .join(binary),
        );
        candidates.push(resource_dir.join("sber-whisper-sidecar").join(binary));
    }

    if let Ok(exe_path) = std::env::current_exe() {
        for base in exe_path.ancestors().take(7) {
            candidates.push(
                base.join("python")
                    .join("dist")
                    .join("sber-whisper-sidecar")
                    .join(binary),
            );
            candidates.push(
                base.join("_up_")
                    .join("python")
                    .join("dist")
                    .join("sber-whisper-sidecar")
                    .join(binary),
            );
            candidates.push(base.join("sber-whisper-sidecar").join(binary));
        }
    }

    // Пакет sber-whisper-asr: сборка для Linux может идти без своего распознавателя.
    #[cfg(target_os = "linux")]
    candidates.push(PathBuf::from("/usr/bin/sber-whisper-asr"));

    for path in candidates {
        checked.push(path.clone());
        if path.exists() {
            return Ok(path);
        }
    }

    Err(format!(
        "bundled sidecar binary '{}' not found (checked {} paths)",
        binary,
        checked.len()
    ))
}

fn allow_script_fallback() -> bool {
    if cfg!(debug_assertions) {
        return true;
    }

    match std::env::var("SBER_WHISPER_ALLOW_SCRIPT_FALLBACK") {
        Ok(raw) => {
            let value = raw.trim();
            value == "1" || value.eq_ignore_ascii_case("true")
        }
        Err(_) => false,
    }
}

fn spawn_sidecar_command(
    app: &AppHandle,
    mut cmd: Command,
    label: &str,
) -> Result<SidecarProcess, String> {
    #[cfg(target_os = "windows")]
    {
        // Запрещаем консольному процессу открывать окно терминала.
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn sidecar '{label}': {e}"))?;
    let pid = child.id();

    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "failed to capture sidecar stdin".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "failed to capture sidecar stdout".to_string())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "failed to capture sidecar stderr".to_string())?;

    spawn_stdout_reader(app.clone(), stdout, pid);
    spawn_stderr_reader(app.clone(), stderr);

    log_line(app, &format!("started sidecar pid={pid} with '{label}'"));
    Ok(SidecarProcess { pid, child, stdin })
}

fn start_sidecar_process(app: &AppHandle) -> Result<SidecarProcess, String> {
    let logs = logs_dir(app)?;
    let mut errors: Vec<String> = Vec::new();

    match find_sidecar_binary(app) {
        Ok(sidecar_bin) => {
            let mut cmd = Command::new(&sidecar_bin);
            cmd.env("SBER_WHISPER_LOG_DIR", logs.to_string_lossy().to_string())
                .env("PYTHONUNBUFFERED", "1")
                .env("PYTHONIOENCODING", "utf-8")
                .env("PYTHONUTF8", "1");

            match spawn_sidecar_command(app, cmd, &sidecar_bin.to_string_lossy()) {
                Ok(proc) => return Ok(proc),
                Err(e) => errors.push(e),
            }
        }
        Err(e) => {
            log_line(app, &e);
            errors.push(e);
        }
    }

    if !allow_script_fallback() {
        return Err(format!(
            "failed to start bundled ASR sidecar; reinstall app. details: {}",
            errors.join(" | ")
        ));
    }

    log_line(
        app,
        "sidecar script fallback enabled; attempting to run python/asr_service.py",
    );
    let script = find_python_script(app)?;
    let script_arg = script.to_string_lossy().to_string();

    let mut attempts: Vec<(String, Vec<String>)> = Vec::new();

    // В dev-режиме приоритетно пробуем локальный .venv-sidecar рядом со скриптом.
    if let Some(script_dir) = script.parent() {
        #[cfg(target_os = "windows")]
        let venv_python = script_dir
            .join(".venv-sidecar")
            .join("Scripts")
            .join("python.exe");
        #[cfg(not(target_os = "windows"))]
        let venv_python = script_dir.join(".venv-sidecar").join("bin").join("python");

        if venv_python.exists() {
            attempts.push((
                venv_python.to_string_lossy().to_string(),
                vec![script_arg.clone()],
            ));
        }
    }

    attempts.push(("python".to_string(), vec![script_arg.clone()]));
    attempts.push(("python3".to_string(), vec![script_arg.clone()]));

    #[cfg(target_os = "windows")]
    attempts.push(("py".to_string(), vec!["-3".to_string(), script_arg]));

    let mut last_err = String::new();

    for (bin, args) in attempts {
        let mut cmd = Command::new(&bin);
        cmd.args(args)
            .env("SBER_WHISPER_LOG_DIR", logs.to_string_lossy().to_string())
            .env("PYTHONUNBUFFERED", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1");

        match spawn_sidecar_command(app, cmd, &bin) {
            Ok(proc) => return Ok(proc),
            Err(e) => {
                last_err = e;
                errors.push(last_err.clone());
            }
        }
    }

    Err(format!(
        "failed to start sidecar process ({last_err}); details: {}",
        errors.join(" | ")
    ))
}

fn spawn_stdout_reader(app: AppHandle, stdout: ChildStdout, pid: u32) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut buffer: Vec<u8> = Vec::new();

        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer) {
                Ok(0) => break,
                Ok(_) => {
                    while let Some(last) = buffer.last() {
                        if *last == b'\n' || *last == b'\r' {
                            buffer.pop();
                        } else {
                            break;
                        }
                    }
                    if buffer.is_empty() {
                        continue;
                    }

                    let raw = match String::from_utf8(buffer.clone()) {
                        Ok(text) => text,
                        Err(_) => {
                            log_line(
                                &app,
                                "sidecar stdout contained non-UTF8 bytes; decoding lossy",
                            );
                            String::from_utf8_lossy(&buffer).into_owned()
                        }
                    };

                    match serde_json::from_str::<Value>(&raw) {
                        Ok(payload) => {
                            if payload.get("event") == Some(&Value::String("ready".to_string())) {
                                log_line(&app, "sidecar ready event received");
                            }
                            crate::handle_sidecar_event(&app, payload);
                        }
                        Err(e) => {
                            log_line(&app, &format!("invalid sidecar JSON '{raw}': {e}"));
                        }
                    }
                }
                Err(e) => {
                    log_line(&app, &format!("sidecar stdout read error: {e}"));
                    break;
                }
            }
        }

        // Очищаем слот только если в нём всё ещё этот же PID, чтобы не затереть уже перезапущенный процесс.
        let shared = app.state::<SharedState>();
        let was_current = match shared.sidecar.lock() {
            Ok(mut guard) if guard.as_ref().is_some_and(|p| p.pid == pid) => {
                guard.take();
                true
            }
            _ => false,
        };

        if was_current && !shared.shutdown.load(Ordering::SeqCst) {
            log_line(
                &app,
                &format!("sidecar pid={pid} stdout closed unexpectedly"),
            );
            crate::handle_sidecar_disconnected(&app);
        }
    });
}

fn spawn_stderr_reader(app: AppHandle, stderr: ChildStderr) {
    std::thread::spawn(move || {
        let reader = BufReader::new(stderr);
        for raw in reader.lines().map_while(Result::ok) {
            if !raw.trim().is_empty() {
                log_line(&app, &format!("sidecar stderr: {raw}"));
            }
        }
    });
}

fn write_sidecar_command(proc: &mut SidecarProcess, command: &Value) -> Result<(), String> {
    let line = format!("{}\n", command);
    proc.stdin
        .write_all(line.as_bytes())
        .map_err(|e| format!("failed to write sidecar command: {e}"))?;
    proc.stdin
        .flush()
        .map_err(|e| format!("failed to flush sidecar command: {e}"))?;
    Ok(())
}

fn boot_fresh_sidecar(
    app: &AppHandle,
    slot: &mut Option<SidecarProcess>,
    settings: &AppSettings,
) -> Result<(), String> {
    if let Some(mut old) = slot.take() {
        let _ = old.child.kill();
        let _ = old.child.wait();
    }

    emit_asr_event(
        app,
        &json!({
            "event": "model_loading",
            "model": settings.model_variant,
            "stage": "starting_sidecar",
        }),
    );

    let proc = slot.insert(start_sidecar_process(app)?);
    write_sidecar_command(proc, &sidecar_config_command(settings))?;
    write_sidecar_command(proc, &json!({ "command": "init" }))?;
    Ok(())
}

fn process_needs_restart(app: &AppHandle, slot: &mut Option<SidecarProcess>) -> bool {
    let Some(proc) = slot.as_mut() else {
        return true;
    };

    match proc.child.try_wait() {
        Ok(Some(status)) => {
            log_line(app, &format!("sidecar exited with status {status}"));
            true
        }
        Ok(None) => false,
        Err(e) => {
            log_line(app, &format!("sidecar try_wait failed: {e}"));
            true
        }
    }
}

pub fn is_sidecar_running(shared: &SharedState) -> bool {
    let Ok(mut guard) = shared.sidecar.lock() else {
        return false;
    };
    match guard.as_mut() {
        Some(proc) => matches!(proc.child.try_wait(), Ok(None)),
        None => false,
    }
}

pub fn ensure_sidecar_running(app: &AppHandle, shared: &SharedState) -> Result<(), String> {
    let settings = shared
        .settings
        .lock()
        .map_err(|_| "failed to lock settings mutex".to_string())?
        .clone();
    let mut guard = shared
        .sidecar
        .lock()
        .map_err(|_| "failed to lock sidecar mutex".to_string())?;

    if process_needs_restart(app, &mut guard) {
        boot_fresh_sidecar(app, &mut guard, &settings)?;
    }

    Ok(())
}

// Отправляет команду в sidecar. При обрыве канала (BrokenPipe) один раз прозрачно
// перезапускает sidecar и повторяет команду, чтобы диктовка не требовала повторного нажатия.
pub fn send_sidecar_command(app: &AppHandle, command: Value) -> Result<(), String> {
    let shared = app.state::<SharedState>();
    let settings = shared
        .settings
        .lock()
        .map_err(|_| "failed to lock settings mutex".to_string())?
        .clone();

    let mut guard = shared
        .sidecar
        .lock()
        .map_err(|_| "failed to lock sidecar mutex".to_string())?;

    if process_needs_restart(app, &mut guard) {
        boot_fresh_sidecar(app, &mut guard, &settings)?;
    }

    let first_attempt = guard
        .as_mut()
        .ok_or_else(|| "sidecar is not available".to_string())
        .and_then(|proc| write_sidecar_command(proc, &command));

    if first_attempt.is_ok() {
        return Ok(());
    }

    let first_err = first_attempt.unwrap_err();
    log_line(
        app,
        &format!("sidecar write failed ({first_err}); restarting sidecar and retrying once"),
    );

    boot_fresh_sidecar(app, &mut guard, &settings)?;
    let proc = guard
        .as_mut()
        .ok_or_else(|| "sidecar is not available after restart".to_string())?;
    write_sidecar_command(proc, &command)
}

pub fn cleanup_sidecar(app: &AppHandle) {
    app.state::<SharedState>()
        .shutdown
        .store(true, Ordering::SeqCst);
    stop_sidecar(app);
}

// Остановленный sidecar запустится снова при следующей диктовке.
pub fn stop_sidecar(app: &AppHandle) {
    let proc_to_stop = {
        let shared = app.state::<SharedState>();
        let taken = match shared.sidecar.lock() {
            Ok(mut guard) => guard.take(),
            Err(_) => None,
        };
        taken
    };

    if let Some(mut proc) = proc_to_stop {
        let _ = proc
            .stdin
            .write_all(format!("{}\n", json!({ "command": "shutdown" })).as_bytes());
        let _ = proc.stdin.flush();
        let _ = proc.child.kill();
        let _ = proc.child.wait();
    }
}
