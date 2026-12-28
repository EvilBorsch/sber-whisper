use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gtk::prelude::WidgetExt;
use gtk_layer_shell::{Edge, Layer, LayerShell};
use sber_whisper_core::{Caret, FocusedInput, ScreenRect};
use serde::Deserialize;
use tauri::{Manager, WebviewWindow};

use super::FocusSample;
use crate::i18n::tr;
use crate::overlay::POPUP_BOTTOM_GAP;
use crate::paste::is_wayland_session;

const HELPER_RESTART_COOLDOWN: Duration = Duration::from_secs(5);

// Небольшой AT-SPI2 helper на Python позволяет не требовать C-заголовки libatspi при сборке.
const ATSPI_HELPER_SCRIPT: &str = r#"
import json, sys
try:
    import gi
    gi.require_version('Atspi', '2.0')
    from gi.repository import Atspi
except Exception:
    sys.exit(1)

def emit_focus(acc):
    try:
        if acc is None:
            print('null', flush=True)
            return
        states = acc.get_state_set()
        editable = states.contains(Atspi.StateType.EDITABLE)
        role = acc.get_role()
        is_password = role == Atspi.Role.PASSWORD_TEXT
        comp = acc.get_component_iface()
        if comp is None:
            print('null', flush=True)
            return
        ext = comp.get_extents(Atspi.CoordType.SCREEN)
        caret = None
        if editable and not is_password:
            try:
                ti = acc.get_text_iface()
                if ti is not None:
                    offset = ti.get_caret_offset()
                    cext = ti.get_character_extents(max(0, offset), Atspi.CoordType.SCREEN)
                    used_prev = False
                    if cext.height <= 0 and offset > 0:
                        cext = ti.get_character_extents(offset - 1, Atspi.CoordType.SCREEN)
                        used_prev = True
                    if cext.height >= 1:
                        cx = int(cext.x + cext.width) if used_prev else int(cext.x)
                        caret = {
                            'x': cx,
                            'y': int(cext.y),
                            'width': 2,
                            'height': max(20, int(cext.height)),
                        }
            except Exception:
                caret = None
        app = acc.get_application()
        app_name = app.get_name() if app else ''
        pid = acc.get_process_id() if hasattr(acc, 'get_process_id') else 0
        payload = {
            'x': int(ext.x),
            'y': int(ext.y),
            'width': int(ext.width),
            'height': int(ext.height),
            'caret': caret,
            'app_name': str(app_name or ''),
            'pid': max(0, int(pid or 0)),
            'is_editable': bool(editable),
            'is_password': bool(is_password),
        }
        print(json.dumps(payload), flush=True)
    except Exception:
        print('null', flush=True)

def on_focus(ev):
    if ev.detail1 == 1:
        emit_focus(ev.source)
    else:
        print('null', flush=True)

def on_caret(ev):
    emit_focus(ev.source)

def on_deactivate(_ev):
    print('null', flush=True)

focus_listener = Atspi.EventListener.new(on_focus)
focus_listener.register('object:state-changed:focused')
caret_listener = Atspi.EventListener.new(on_caret)
caret_listener.register('object:text-caret-moved')
deactivate_listener = Atspi.EventListener.new(on_deactivate)
deactivate_listener.register('window:deactivate')
Atspi.event_main()
"#;

#[derive(Deserialize)]
struct LinuxFocusPayload {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    #[serde(default)]
    caret: Option<ScreenRect>,
    app_name: String,
    pid: u32,
    is_editable: bool,
    is_password: bool,
}

fn check_atspi_bus() -> bool {
    let gsettings_ok = Command::new("gsettings")
        .args([
            "get",
            "org.gnome.desktop.interface",
            "toolkit-accessibility",
        ])
        .output()
        .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "true")
        .unwrap_or(false);

    if gsettings_ok {
        return true;
    }

    Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.a11y.Bus",
            "--object-path",
            "/org/a11y/bus",
            "--method",
            "org.a11y.Status.IsEnabled",
        ])
        .output()
        .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains("true"))
        .unwrap_or(false)
}

fn has_python_atspi() -> bool {
    Command::new("python3")
        .args([
            "-c",
            "import gi; gi.require_version('Atspi', '2.0'); from gi.repository import Atspi",
        ])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn accessibility_problem() -> Option<&'static str> {
    if is_wayland_session() {
        Some(tr(
            "На Wayland приложение не знает, где на экране поле ввода.",
            "On Wayland the app cannot tell where a field is on the screen.",
        ))
    } else if !check_atspi_bus() {
        Some(tr(
            "Включите специальные возможности (AT-SPI2) в настройках рабочего стола.",
            "Enable Desktop Accessibility (AT-SPI2) in your desktop environment settings.",
        ))
    } else if !has_python_atspi() {
        Some(tr(
            "Установите python3-gi и gir1.2-atspi-2.0, чтобы кнопка появлялась у полей ввода.",
            "Install python3-gi and gir1.2-atspi-2.0 to enable focused input detection on Linux.",
        ))
    } else {
        None
    }
}

pub fn open_accessibility_settings() -> Result<(), String> {
    let candidates: &[(&str, &[&str])] = &[
        ("gnome-control-center", &["universal-access"]),
        ("systemsettings", &["kcm_access"]),
        ("systemsettings5", &["kcm_access"]),
    ];

    for (cmd, args) in candidates {
        if Command::new(cmd).args(*args).spawn().is_ok() {
            return Ok(());
        }
    }

    Err("Could not open Linux accessibility settings automatically. Enable AT-SPI2 in your desktop settings.".to_string())
}

pub fn configure_non_activating_window(window: &WebviewWindow) {
    let windows = &window.config().app.windows;
    if let Some(config) = windows.iter().find(|w| w.label == window.label()) {
        set_window_size(window, config.width as i32, config.height as i32);
    }
    if window.label() != "popup" || !gtk_layer_shell::is_supported() {
        return;
    }
    // Обычное окно на Wayland композитор ставит сам и отдаёт ему фокус, поэтому плашка — слой поверх окон.
    if let Ok(popup) = window.gtk_window() {
        popup.unrealize();
        popup.init_layer_shell();
        popup.set_layer(Layer::Overlay);
        popup.set_anchor(Edge::Bottom, true);
        popup.set_layer_shell_margin(Edge::Bottom, POPUP_BOTTOM_GAP as i32);
    }
}

// У окон с resizable: false GTK не слушает обычную смену размера и оставляет 200×200.
fn set_window_size(window: &WebviewWindow, width: i32, height: i32) {
    if let Ok(gtk_window) = window.gtk_window() {
        gtk_window.set_size_request(width, height);
    }
}

pub fn set_window_frame(window: &WebviewWindow, frame: ScreenRect) {
    set_window_size(window, frame.width, frame.height);
    let _ = window.set_position(tauri::LogicalPosition::new(frame.x, frame.y));
}

pub struct FocusPoller {
    latest: Arc<Mutex<Option<FocusSample>>>,
    child: Option<Child>,
    last_spawn_attempt: Option<Instant>,
}

impl FocusPoller {
    pub fn new() -> Self {
        Self {
            latest: Arc::new(Mutex::new(None)),
            child: None,
            last_spawn_attempt: None,
        }
    }

    fn ensure_helper(&mut self) {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => return,
                Ok(Some(_)) | Err(_) => {
                    self.child = None;
                    if let Ok(mut guard) = self.latest.lock() {
                        *guard = None;
                    }
                }
            }
        }

        if self
            .last_spawn_attempt
            .is_some_and(|t| t.elapsed() < HELPER_RESTART_COOLDOWN)
        {
            return;
        }
        self.last_spawn_attempt = Some(Instant::now());

        let Ok(mut child) = Command::new("python3")
            .args(["-u", "-c", ATSPI_HELPER_SCRIPT])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return;
        };

        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return;
        };

        let latest = Arc::clone(&self.latest);
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                let next = if trimmed.is_empty() || trimmed == "null" {
                    None
                } else {
                    serde_json::from_str::<LinuxFocusPayload>(trimmed)
                        .ok()
                        .map(|p| FocusSample {
                            input: FocusedInput {
                                rect: ScreenRect {
                                    x: p.x,
                                    y: p.y,
                                    width: p.width,
                                    height: p.height,
                                },
                                caret: p.caret.map(Caret::At),
                                key_presses: None,
                                app_name: p.app_name,
                                pid: p.pid,
                                is_editable: p.is_editable,
                                is_password: p.is_password,
                            },
                            monitor: None,
                            scale: 1.0,
                        })
                };
                if let Ok(mut guard) = latest.lock() {
                    *guard = next;
                }
            }
            if let Ok(mut guard) = latest.lock() {
                *guard = None;
            }
        });

        self.child = Some(child);
    }

    pub(crate) fn query(&mut self) -> Option<FocusSample> {
        self.ensure_helper();
        self.latest.lock().ok().and_then(|g| g.clone())
    }
}

impl Drop for FocusPoller {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
