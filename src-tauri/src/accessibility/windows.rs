use std::path::Path;
use std::process::Command;

use sber_whisper_core::{FocusedInput, MonitorBounds, ScreenRect};
use tauri::WebviewWindow;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationValuePattern, UIA_ComboBoxControlTypeId,
    UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_TextEditPatternId, UIA_TextPatternId,
    UIA_ValuePatternId,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use super::{AccessibilityStatus, FocusSample};

pub fn check_accessibility_status() -> AccessibilityStatus {
    AccessibilityStatus {
        granted: true,
        can_request: false,
        platform: "windows".to_string(),
        detail: "Windows UI Automation is available without additional permissions.".to_string(),
    }
}

pub fn open_accessibility_settings() -> Result<(), String> {
    Command::new("cmd")
        .args(["/C", "start", "", "ms-settings:easeofaccess"])
        .spawn()
        .map_err(|e| format!("failed to open Windows accessibility settings: {e}"))?;
    Ok(())
}

// Добавляет WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, чтобы клик по триггеру/пилюле не забирал фокус.
pub fn configure_non_activating_window(window: &WebviewWindow) {
    let Ok(raw_hwnd) = window.hwnd() else {
        return;
    };
    let hwnd = HWND(raw_hwnd.0);
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let desired = style | (WS_EX_NOACTIVATE.0 as isize) | (WS_EX_TOOLWINDOW.0 as isize);
        if desired != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

pub struct FocusPoller {
    uia: Option<IUIAutomation>,
    com_initialized: bool,
}

impl FocusPoller {
    pub fn new() -> Self {
        let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let uia = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok() };
        Self {
            uia,
            com_initialized,
        }
    }

    pub(crate) fn query(&mut self) -> Option<FocusSample> {
        let uia = self.uia.as_ref()?;
        let elem = unsafe { uia.GetFocusedElement().ok()? };

        let enabled = unsafe { elem.CurrentIsEnabled().ok()?.as_bool() };
        let focusable = unsafe { elem.CurrentIsKeyboardFocusable().ok()?.as_bool() };
        let offscreen = unsafe {
            elem.CurrentIsOffscreen()
                .map(|b| b.as_bool())
                .unwrap_or(false)
        };
        if !enabled || !focusable || offscreen {
            return None;
        }

        let is_password = unsafe { elem.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(false) };
        let control_type = unsafe { elem.CurrentControlType().ok()? };

        let value_pattern = unsafe {
            elem.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok()
        };
        let has_text_edit_pattern =
            unsafe { elem.GetCurrentPattern(UIA_TextEditPatternId).is_ok() };
        let has_text_pattern = unsafe { elem.GetCurrentPattern(UIA_TextPatternId).is_ok() };

        let is_text_control = control_type == UIA_EditControlTypeId
            || control_type == UIA_DocumentControlTypeId
            || control_type == UIA_ComboBoxControlTypeId;

        // Read-only веб-страницы имеют Document + TextPattern, но не имеют TextEditPattern.
        let is_editable = if let Some(ref vp) = value_pattern {
            let read_only = unsafe { vp.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(true) };
            !read_only && (is_text_control || has_text_pattern || has_text_edit_pattern)
        } else if has_text_edit_pattern {
            true
        } else {
            control_type == UIA_EditControlTypeId
        };

        let raw_rect = unsafe { elem.CurrentBoundingRectangle().ok()? };
        let pid = unsafe { elem.CurrentProcessId().ok()? }.max(0) as u32;
        let app_name = process_name_from_pid(pid).unwrap_or_default();

        let (rect, monitor, scale) = physical_rect_and_monitor(raw_rect);

        Some(FocusSample {
            input: FocusedInput {
                rect,
                app_name,
                pid,
                is_editable,
                is_password,
            },
            monitor,
            scale,
        })
    }
}

impl Drop for FocusPoller {
    fn drop(&mut self) {
        self.uia = None;
        if self.com_initialized {
            unsafe { CoUninitialize() };
        }
    }
}

fn process_name_from_pid(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? };
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok()
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    if !ok || len == 0 {
        return None;
    }
    let full_path = String::from_utf16_lossy(&buf[..len as usize]);
    Path::new(&full_path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
}

fn physical_rect_and_monitor(raw: RECT) -> (ScreenRect, Option<MonitorBounds>, f64) {
    let center = POINT {
        x: raw.left + (raw.right - raw.left) / 2,
        y: raw.top + (raw.bottom - raw.top) / 2,
    };

    let hmonitor = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut dpi_x: u32 = 96;
    let mut dpi_y: u32 = 96;
    let _ = unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let scale = (dpi_x.max(96) as f64) / 96.0;

    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor = if unsafe { GetMonitorInfoW(hmonitor, &mut info).as_bool() } {
        let work = info.rcWork;
        Some(MonitorBounds {
            x: work.left,
            y: work.top,
            width: work.right - work.left,
            height: work.bottom - work.top,
        })
    } else {
        None
    };

    let rect = ScreenRect {
        x: raw.left,
        y: raw.top,
        width: raw.right - raw.left,
        height: raw.bottom - raw.top,
    };

    (rect, monitor, scale)
}
