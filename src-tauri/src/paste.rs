use std::thread;
use std::time::{Duration, Instant};

use arboard::Clipboard;
use enigo::{Direction, Enigo, Key, Keyboard, Settings as EnigoSettings};
use serde_json::json;
use tauri::{AppHandle, Manager};

use crate::i18n::tr;
use crate::{emit_asr_event, log_line, SharedState};

const MODIFIER_WAIT_LIMIT: Duration = Duration::from_millis(250);
const MODIFIER_POLL_STEP: Duration = Duration::from_millis(15);

#[cfg(target_os = "windows")]
fn any_modifier_pressed() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };

    const KEYS: [u16; 5] = [VK_CONTROL.0, VK_MENU.0, VK_SHIFT.0, VK_LWIN.0, VK_RWIN.0];
    KEYS.iter()
        .any(|&vk| unsafe { GetAsyncKeyState(vk as i32) } < 0)
}

#[cfg(target_os = "macos")]
fn any_modifier_pressed() -> bool {
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn CGEventSourceKeyState(state_id: i32, key: u16) -> bool;
    }

    // kCGEventSourceStateCombinedSessionState = 1; Left/Right Cmd, Option, Ctrl, Shift.
    const COMBINED_SESSION_STATE: i32 = 1;
    const MODIFIER_KEYCODES: [u16; 8] = [55, 54, 58, 61, 59, 62, 56, 60];
    MODIFIER_KEYCODES
        .iter()
        .any(|&code| unsafe { CGEventSourceKeyState(COMBINED_SESSION_STATE, code) })
}

// Ждём отпускания модификаторов хоткея (Ctrl/Cmd/Alt/Shift), чтобы синтетическая вставка
// не слилась с зажатыми клавишами пользователя.
fn wait_for_modifiers_release() {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let start = Instant::now();
        while start.elapsed() < MODIFIER_WAIT_LIMIT && any_modifier_pressed() {
            thread::sleep(MODIFIER_POLL_STEP);
        }
        // Короткая пауза даёт целевому приложению увидеть обновлённый буфер обмена.
        thread::sleep(Duration::from_millis(40));
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (MODIFIER_WAIT_LIMIT, MODIFIER_POLL_STEP, Instant::now());
        thread::sleep(Duration::from_millis(75));
    }
}

fn send_enigo_paste(modifier: Key, v_key: Key) -> Result<(), String> {
    let mut enigo =
        Enigo::new(&EnigoSettings::default()).map_err(|e| format!("enigo init failed: {e}"))?;
    enigo
        .key(modifier, Direction::Press)
        .map_err(|e| format!("modifier press failed: {e}"))?;
    let result = enigo
        .key(v_key, Direction::Click)
        .map_err(|e| format!("V key press failed: {e}"));
    let release = enigo
        .key(modifier, Direction::Release)
        .map_err(|e| format!("modifier release failed: {e}"));
    result.and(release)
}

#[cfg(target_os = "windows")]
fn send_paste_keystroke() -> Result<(), String> {
    // Raw VK_V не зависит от текущей раскладки клавиатуры.
    send_enigo_paste(Key::Control, Key::Other(0x56))
}

#[cfg(target_os = "macos")]
fn send_paste_keystroke() -> Result<(), String> {
    if crate::accessibility::accessibility_problem().is_some() {
        return Err("macOS Accessibility permission not granted".to_string());
    }
    // Raw kVK_ANSI_V не зависит от текущей раскладки клавиатуры.
    send_enigo_paste(Key::Meta, Key::Other(9))
}

#[cfg(target_os = "linux")]
pub(crate) fn is_wayland_session() -> bool {
    std::env::var("XDG_SESSION_TYPE")
        .map(|v| v.eq_ignore_ascii_case("wayland"))
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn send_paste_keystroke() -> Result<(), String> {
    use std::process::Command;

    if is_wayland_session() {
        let tools: [(&str, &[&str]); 2] = [
            ("wtype", &["-M", "ctrl", "-k", "v", "-m", "ctrl"]),
            ("ydotool", &["key", "29:1", "47:1", "47:0", "29:0"]),
        ];
        // wtype возвращает 0 и тогда, когда рабочий стол не дал ему печатать: отказ виден только в stderr.
        let pasted = tools.iter().any(|(tool, args)| {
            Command::new(tool).args(*args).output().is_ok_and(|output| {
                output.status.success()
                    && !String::from_utf8_lossy(&output.stderr).contains("error")
            })
        });
        if pasted {
            return Ok(());
        }

        return Err("Wayland paste failed: neither wtype nor ydotool succeeded".to_string());
    }

    send_enigo_paste(Key::Control, Key::Unicode('v'))
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn send_paste_keystroke() -> Result<(), String> {
    send_enigo_paste(Key::Control, Key::Unicode('v'))
}

fn paste_failure_message() -> &'static str {
    #[cfg(target_os = "macos")]
    if crate::accessibility::accessibility_problem().is_some() {
        return tr(
            "Текст в буфере обмена. Чтобы он вставлялся сам, дайте Универсальный доступ.",
            "Text is on the clipboard. Allow Accessibility access to insert it automatically.",
        );
    }
    #[cfg(target_os = "linux")]
    if is_wayland_session() {
        return tr(
            "Текст в буфере обмена. Для автовставки нужны wtype и разрешение рабочего стола.",
            "Text is on the clipboard. Inserting it needs wtype and the desktop's permission.",
        );
    }
    if cfg!(target_os = "macos") {
        tr(
            "Не удалось вставить текст. Он в буфере обмена: нажмите Cmd+V.",
            "Could not insert the text. It is on the clipboard: press Cmd+V.",
        )
    } else {
        tr(
            "Не удалось вставить текст. Он в буфере обмена: нажмите Ctrl+V.",
            "Could not insert the text. It is on the clipboard: press Ctrl+V.",
        )
    }
}

// Храним Clipboard в SharedState, чтобы на X11/Wayland владение буфером не сбрасывалось до вставки.
pub(crate) fn copy_to_clipboard(app: &AppHandle, text: &str) -> Result<(), String> {
    let shared = app.state::<SharedState>();
    let mut guard = shared
        .clipboard
        .lock()
        .map_err(|_| "failed to lock clipboard mutex".to_string())?;

    if guard.is_none() {
        *guard = Some(Clipboard::new().map_err(|e| e.to_string())?);
    }

    if let Some(cb) = guard.as_mut() {
        if cb.set_text(text.to_string()).is_ok() {
            return Ok(());
        }
    }

    let mut fresh = Clipboard::new().map_err(|e| e.to_string())?;
    fresh
        .set_text(text.to_string())
        .map_err(|e| e.to_string())?;
    *guard = Some(fresh);
    Ok(())
}

// Кладёт текст в буфер обмена и вставляет его в фокусное приложение через Cmd+V / Ctrl+V.
// Буфер намеренно не восстанавливается: текст остаётся резервной копией диктовки.
pub fn insert_transcript(app: &AppHandle, session_id: u64, text: &str) {
    if let Err(e) = copy_to_clipboard(app, text) {
        log_line(app, &format!("clipboard copy failed: {e}"));
        emit_asr_event(
            app,
            &json!({
                "event": "error",
                "session_id": session_id,
                "message": tr(
                    "Не удалось скопировать текст в буфер обмена.",
                    "Could not copy the text to the clipboard.",
                )
            }),
        );
        return;
    }

    wait_for_modifiers_release();

    match send_paste_keystroke() {
        Ok(_) => {
            log_line(app, "transcript inserted at cursor");
            emit_asr_event(
                app,
                &json!({ "event": "text_inserted", "session_id": session_id }),
            );
        }
        Err(e) => {
            log_line(app, &format!("paste keystroke failed: {e}"));
            emit_asr_event(
                app,
                &json!({
                    "event": "error",
                    "session_id": session_id,
                    "message": paste_failure_message()
                }),
            );
        }
    }
}
