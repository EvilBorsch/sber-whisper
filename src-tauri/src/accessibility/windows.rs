use std::path::Path;
use std::process::Command;

use sber_whisper_core::{estimate_single_line_caret_rect, FocusedInput, MonitorBounds, ScreenRect};
use tauri::WebviewWindow;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTextPattern2, IUIAutomationTextRange, IUIAutomationValuePattern,
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character,
    TextUnit_Line, UIA_ComboBoxControlTypeId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_TextEditPatternId, UIA_TextPattern2Id, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowLongPtrW, GetWindowThreadProcessId,
    SetWindowLongPtrW, SetWindowPos, GUITHREADINFO, GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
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
        let caret = if is_editable && !is_password {
            query_caret_rect(&elem, rect, scale)
                .or_else(query_win32_caret_rect)
                .or_else(|| {
                    if control_type == UIA_EditControlTypeId
                        || control_type == UIA_ComboBoxControlTypeId
                    {
                        let value = value_pattern
                            .as_ref()
                            .and_then(|vp| unsafe { vp.CurrentValue().ok() })
                            .map(|b| b.to_string())
                            .unwrap_or_default();
                        estimate_single_line_caret_rect(rect, &value, scale)
                    } else {
                        None
                    }
                })
        } else {
            None
        };

        Some(FocusSample {
            input: FocusedInput {
                rect,
                caret,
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

fn query_caret_rect(
    elem: &IUIAutomationElement,
    input_rect: ScreenRect,
    scale: f64,
) -> Option<ScreenRect> {
    if let Ok(tp2) =
        unsafe { elem.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id) }
    {
        let mut is_active = windows::core::BOOL(0);
        if let Ok(range) = unsafe { tp2.GetCaretRange(&mut is_active) } {
            if let Some(rect) = caret_rect_from_text_range(&range, input_rect, scale) {
                return Some(rect);
            }
        }
    }

    if let Ok(tp) =
        unsafe { elem.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }
    {
        if let Ok(selection) = unsafe { tp.GetSelection() } {
            let count = unsafe { selection.Length().unwrap_or(0) };
            if count > 0 {
                if let Ok(range) = unsafe { selection.GetElement(0) } {
                    if let Some(rect) = caret_rect_from_text_range(&range, input_rect, scale) {
                        return Some(rect);
                    }
                }
            }
        }
    }

    None
}

fn is_usable_uia_rect(
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    input_rect: ScreenRect,
    scale: f64,
    reject_wide: bool,
) -> bool {
    if height < 1.0 || width < 0.0 {
        return false;
    }
    if left == 0.0 && top == 0.0 && (input_rect.x > 64 || input_rect.y > 64) {
        return false;
    }
    if reject_wide && width > 24.0 * scale {
        return false;
    }
    let pad = 48.0 * scale;
    let in_x = left >= input_rect.x as f64 - pad
        && left <= (input_rect.x + input_rect.width) as f64 + pad;
    let in_y = top >= input_rect.y as f64 - pad
        && top <= (input_rect.y + input_rect.height) as f64 + pad;
    in_x && in_y
}

// Chromium/Electron для свёрнутого диапазона часто отдают пустой массив прямоугольников
// или прямоугольник на всю ширину поля, поэтому проверяем соседние символы и текст до каретки.
fn caret_rect_from_text_range(
    range: &IUIAutomationTextRange,
    input_rect: ScreenRect,
    scale: f64,
) -> Option<ScreenRect> {
    let min_line_h = (22.0 * scale).round().max(16.0);
    let is_collapsed = unsafe {
        range
            .CompareEndpoints(
                TextPatternRangeEndpoint_Start,
                range,
                TextPatternRangeEndpoint_End,
            )
            .map(|c| c == 0)
            .unwrap_or(true)
    };

    if let Some((left, top, width, height)) = last_rect_from_text_range(range) {
        if is_usable_uia_rect(left, top, width, height, input_rect, scale, is_collapsed) {
            return Some(ScreenRect {
                x: (left + width).round() as i32,
                y: top.round() as i32,
                width: 2,
                height: height.max(min_line_h).round() as i32,
            });
        }
    }

    let mut moved_prev = 0;
    if let Ok(prev_range) = unsafe { range.Clone() } {
        moved_prev = unsafe {
            prev_range
                .MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1)
                .unwrap_or(0)
        };
        if moved_prev != 0 {
            if let Some((left, top, width, height)) = last_rect_from_text_range(&prev_range) {
                if is_usable_uia_rect(left, top, width, height, input_rect, scale, false) {
                    return Some(ScreenRect {
                        x: (left + width).round() as i32,
                        y: top.round() as i32,
                        width: 2,
                        height: height.max(min_line_h).round() as i32,
                    });
                }
            }
        }
    }

    let mut moved_next = 0;
    if let Ok(next_range) = unsafe { range.Clone() } {
        moved_next = unsafe {
            next_range
                .MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, 1)
                .unwrap_or(0)
        };
        if moved_next != 0 {
            if let Some((left, top, width, height)) = first_rect_from_text_range(&next_range) {
                if is_usable_uia_rect(left, top, width, height, input_rect, scale, false) {
                    return Some(ScreenRect {
                        x: left.round() as i32,
                        y: top.round() as i32,
                        width: 2,
                        height: height.max(min_line_h).round() as i32,
                    });
                }
            }
        }
    }

    if let Ok(line_range) = unsafe { range.Clone() } {
        if unsafe { line_range.ExpandToEnclosingUnit(TextUnit_Line) }.is_ok() {
            // Если слева символов нет (пустое поле или начало строки), ставим каретку в левый край.
            if moved_prev == 0 {
                if let Some((left, top, width, height)) = first_rect_from_text_range(&line_range) {
                    if is_usable_uia_rect(left, top, width, height, input_rect, scale, false) {
                        return Some(ScreenRect {
                            x: left.round() as i32,
                            y: top.round() as i32,
                            width: 2,
                            height: height.max(min_line_h).round() as i32,
                        });
                    }
                }
                return estimate_single_line_caret_rect(input_rect, "", scale);
            }

            if moved_next == 0 {
                if let Some((left, top, width, height)) = last_rect_from_text_range(&line_range) {
                    if is_usable_uia_rect(left, top, width, height, input_rect, scale, false)
                        && width < (input_rect.width as f64 * 0.9)
                    {
                        return Some(ScreenRect {
                            x: (left + width).round() as i32,
                            y: top.round() as i32,
                            width: 2,
                            height: height.max(min_line_h).round() as i32,
                        });
                    }
                }
            }

            if unsafe {
                line_range.MoveEndpointByRange(
                    TextPatternRangeEndpoint_End,
                    range,
                    TextPatternRangeEndpoint_Start,
                )
            }
            .is_ok()
            {
                if let Ok(prefix) = unsafe { line_range.GetText(256) } {
                    if let Some(est) =
                        estimate_single_line_caret_rect(input_rect, &prefix.to_string(), scale)
                    {
                        return Some(est);
                    }
                }
            }
        }
    }

    None
}

fn first_rect_from_text_range(range: &IUIAutomationTextRange) -> Option<(f64, f64, f64, f64)> {
    extract_rect_from_text_range(range, false)
}

fn last_rect_from_text_range(range: &IUIAutomationTextRange) -> Option<(f64, f64, f64, f64)> {
    extract_rect_from_text_range(range, true)
}

fn extract_rect_from_text_range(
    range: &IUIAutomationTextRange,
    pick_last: bool,
) -> Option<(f64, f64, f64, f64)> {
    let sa = unsafe { range.GetBoundingRectangles().ok()? };
    if sa.is_null() {
        return None;
    }

    unsafe {
        let lbound = SafeArrayGetLBound(sa, 1).ok();
        let ubound = SafeArrayGetUBound(sa, 1).ok();
        let mut out = None;
        if let (Some(lb), Some(ub)) = (lbound, ubound) {
            let count = ub - lb + 1;
            if count >= 4 {
                let mut data_ptr = std::ptr::null_mut();
                if SafeArrayAccessData(sa, &mut data_ptr).is_ok() && !data_ptr.is_null() {
                    let values = std::slice::from_raw_parts(data_ptr as *const f64, count as usize);
                    let base = if pick_last {
                        ((count / 4 - 1) * 4) as usize
                    } else {
                        0
                    };
                    let left = values[base];
                    let top = values[base + 1];
                    let width = values[base + 2];
                    let height = values[base + 3];
                    if left.is_finite()
                        && top.is_finite()
                        && width.is_finite()
                        && height.is_finite()
                        && width >= 0.0
                        && height >= 1.0
                    {
                        out = Some((left, top, width, height));
                    }
                    let _ = SafeArrayUnaccessData(sa);
                }
            }
        }
        let _ = SafeArrayDestroy(sa);
        out
    }
}

// Фолбэк для классических Win32-полей (Блокнот, диалоги, WinForms), где UIA TextPattern отсутствует.
fn query_win32_caret_rect() -> Option<ScreenRect> {
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return None;
    }
    let thread_id = unsafe { GetWindowThreadProcessId(fg, None) };
    if thread_id == 0 {
        return None;
    }

    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetGUIThreadInfo(thread_id, &mut info).is_err() } || info.hwndCaret.0.is_null() {
        return None;
    }

    let width = info.rcCaret.right - info.rcCaret.left;
    let height = info.rcCaret.bottom - info.rcCaret.top;
    if height < 6 {
        return None;
    }

    let mut top_left = POINT {
        x: info.rcCaret.left,
        y: info.rcCaret.top,
    };
    if !unsafe { ClientToScreen(info.hwndCaret, &mut top_left).as_bool() } {
        return None;
    }

    Some(ScreenRect {
        x: top_left.x,
        y: top_left.y,
        width: width.max(1),
        height,
    })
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
