use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use sber_whisper_core::{FocusedInput, MonitorBounds, ScreenRect};
use tauri::{AppHandle, Manager, WebviewWindow};

use crate::{overlay, SharedState};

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

const POLL_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
pub(crate) struct FocusSample {
    pub input: FocusedInput,
    pub monitor: Option<MonitorBounds>,
    pub scale: f64,
}

// Что мешает видеть поля ввода; None, если всё в порядке.
pub fn accessibility_problem() -> Option<&'static str> {
    platform::accessibility_problem()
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

pub fn set_window_frame(window: &WebviewWindow, frame: ScreenRect) {
    platform::set_window_frame(window, frame);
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

    app.primary_monitor().ok().flatten().map(|m| to_bounds(&m))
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
        let app = app_for_thread;
        let shared = app.state::<SharedState>();
        let mut poller = platform::FocusPoller::new();

        while !shared.shutdown.load(Ordering::SeqCst) {
            let enabled = shared
                .settings
                .lock()
                .is_ok_and(|settings| settings.input_trigger_enabled);
            let (dictating, from_button) = shared
                .machine
                .lock()
                .map(|m| (m.is_active(), m.started_from_button))
                .unwrap_or_default();

            // Во время диктовки из кнопки она стоит на месте и работает как «Стоп».
            if !(dictating && from_button) {
                let sample = if enabled && !dictating {
                    poller.query()
                } else {
                    None
                };
                let monitor = sample
                    .as_ref()
                    .and_then(|s| s.monitor.or_else(|| resolve_monitor_bounds(&app, &s.input)));
                if let Ok(mut ctrl) = shared.trigger_controller.lock() {
                    let decision = ctrl.evaluate(
                        sample.as_ref().map(|s| &s.input),
                        monitor,
                        sample.as_ref().map_or(1.0, |s| s.scale),
                        Instant::now(),
                    );
                    overlay::place_button(&app, decision);
                }
            }

            match stop_rx.recv_timeout(POLL_INTERVAL) {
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
