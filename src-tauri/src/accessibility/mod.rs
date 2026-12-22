use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use sber_whisper_core::{FocusedInput, MonitorBounds, TriggerDecision};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::{hide_trigger_window, show_trigger_window, SharedState};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as platform;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;

const POLL_INTERVAL_ACTIVE: Duration = Duration::from_millis(100);
const POLL_INTERVAL_DISABLED: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccessibilityStatus {
    pub granted: bool,
    pub can_request: bool,
    pub platform: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerStatePayload {
    pub visible: bool,
    pub mode: String,
    pub app_name: String,
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone)]
pub(crate) struct FocusSample {
    pub input: FocusedInput,
    pub monitor: Option<MonitorBounds>,
    pub scale: f64,
}

pub fn check_accessibility_status() -> AccessibilityStatus {
    platform::check_accessibility_status()
}

pub fn open_accessibility_settings() -> Result<(), String> {
    platform::open_accessibility_settings()
}

pub fn activate_application() {
    #[cfg(target_os = "macos")]
    platform::activate_application();
}

pub fn configure_non_activating_window(window: &WebviewWindow) {
    platform::configure_non_activating_window(window);
}

pub fn emit_trigger_state(app: &AppHandle, payload: &TriggerStatePayload) {
    let _ = app.emit("trigger_state", payload.clone());
}

fn resolve_monitor_bounds(app: &AppHandle, input: &FocusedInput) -> Option<MonitorBounds> {
    let cx = input.rect.x + input.rect.width / 2;
    let cy = input.rect.y + input.rect.height / 2;

    let to_bounds = |m: &tauri::Monitor| -> MonitorBounds {
        let wa = m.work_area();
        if cfg!(target_os = "windows") {
            MonitorBounds {
                x: wa.position.x,
                y: wa.position.y,
                width: wa.size.width as i32,
                height: wa.size.height as i32,
            }
        } else {
            let scale = m.scale_factor().max(1.0);
            MonitorBounds {
                x: (wa.position.x as f64 / scale).round() as i32,
                y: (wa.position.y as f64 / scale).round() as i32,
                width: (wa.size.width as f64 / scale).round() as i32,
                height: (wa.size.height as f64 / scale).round() as i32,
            }
        }
    };

    if let Ok(monitors) = app.available_monitors() {
        for m in &monitors {
            let b = to_bounds(m);
            if cx >= b.x && cx < b.x + b.width && cy >= b.y && cy < b.y + b.height {
                return Some(b);
            }
        }
    }

    app.primary_monitor()
        .ok()
        .flatten()
        .map(|m| to_bounds(&m))
}

pub fn start_monitor(app: AppHandle) {
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    {
        let shared = app.state::<SharedState>();
        if let Ok(mut guard) = shared.accessibility_stop.lock() {
            *guard = Some(stop_tx);
        };
    }

    let app_for_thread = app.clone();
    let handle = thread::spawn(move || {
        let mut poller = platform::FocusPoller::new();
        let mut last_decision = TriggerDecision::Hide;

        loop {
            let shared = app_for_thread.state::<SharedState>();
            if shared.shutdown.load(Ordering::SeqCst) {
                break;
            }

            let enabled = shared
                .settings
                .lock()
                .map(|s| s.input_trigger_enabled)
                .unwrap_or(false);

            if !enabled {
                if last_decision != TriggerDecision::Hide
                    || shared.trigger_visible.load(Ordering::SeqCst)
                {
                    hide_trigger_window(&app_for_thread);
                    last_decision = TriggerDecision::Hide;
                }
                match stop_rx.recv_timeout(POLL_INTERVAL_DISABLED) {
                    Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => continue,
                }
            }

            let dictation_active = shared
                .machine
                .lock()
                .map(|m| m.is_active())
                .unwrap_or(false);

            let sample = if dictation_active {
                None
            } else {
                poller.query()
            };

            let decision = {
                match shared.trigger_controller.lock() {
                    Ok(mut ctrl) => match &sample {
                        Some(s) => {
                            let monitor = s
                                .monitor
                                .or_else(|| resolve_monitor_bounds(&app_for_thread, &s.input));
                            ctrl.evaluate_with_scale(
                                Some(&s.input),
                                monitor,
                                dictation_active,
                                s.scale,
                            )
                        }
                        None => ctrl.evaluate(None, None, dictation_active),
                    },
                    Err(_) => TriggerDecision::Hide,
                }
            };

            // Сверяем с реальным флагом видимости, чтобы внешнее скрытие не рассинхронизировало монитор.
            let is_visible = shared.trigger_visible.load(Ordering::SeqCst);
            let needs_sync = match &decision {
                TriggerDecision::Show { .. } => !is_visible || decision != last_decision,
                TriggerDecision::Hide => is_visible || decision != last_decision,
            };

            if needs_sync {
                match &decision {
                    TriggerDecision::Show { x, y, app_name } => {
                        show_trigger_window(&app_for_thread, *x, *y, app_name);
                    }
                    TriggerDecision::Hide => {
                        hide_trigger_window(&app_for_thread);
                    }
                }
                last_decision = decision;
            }

            match stop_rx.recv_timeout(POLL_INTERVAL_ACTIVE) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    });

    let shared = app.state::<SharedState>();
    if let Ok(mut guard) = shared.accessibility_thread.lock() {
        *guard = Some(handle);
    };
}

pub fn cleanup_accessibility(app: &AppHandle) {
    let handle = {
        let shared = app.state::<SharedState>();
        shared.shutdown.store(true, Ordering::SeqCst);
        if let Ok(mut stop) = shared.accessibility_stop.lock() {
            if let Some(tx) = stop.take() {
                let _ = tx.send(());
            }
        }
        shared
            .accessibility_thread
            .lock()
            .ok()
            .and_then(|mut g| g.take())
    };

    if let Some(handle) = handle {
        let _ = handle.join();
    }
}
