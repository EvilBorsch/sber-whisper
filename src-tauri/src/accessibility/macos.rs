use std::ffi::{c_char, c_void, CStr};
use std::process::Command;
use std::ptr;

use sber_whisper_core::{estimate_single_line_caret_rect, FocusedInput, MonitorBounds, ScreenRect};
use tauri::WebviewWindow;

use super::{AccessibilityStatus, FocusSample};

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFBooleanRef = *const c_void;
type CFDictionaryRef = *const c_void;
type AXUIElementRef = *const c_void;
type AXValueRef = *const c_void;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_AX_ERROR_SUCCESS: i32 = 0;
const K_AX_VALUE_TYPE_CGPOINT: i32 = 1;
const K_AX_VALUE_TYPE_CGSIZE: i32 = 2;
const K_AX_VALUE_TYPE_CGRECT: i32 = 3;
const K_AX_VALUE_TYPE_CFRANGE: i32 = 4;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CFRange {
    location: isize,
    length: isize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFBooleanTrue: CFBooleanRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;

    fn CFRelease(cf: CFTypeRef);
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(boolean: CFBooleanRef) -> bool;
    fn CFStringCreateWithBytes(
        alloc: CFTypeRef,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external_representation: bool,
    ) -> CFStringRef;
    fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFDictionaryRef;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    static kAXTrustedCheckOptionPrompt: CFStringRef;

    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementCopyParameterizedAttributeValue(
        element: AXUIElementRef,
        parameterized_attribute: CFStringRef,
        parameter: CFTypeRef,
        result: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementIsAttributeSettable(
        element: AXUIElementRef,
        attribute: CFStringRef,
        settable: *mut u8,
    ) -> i32;
    fn AXUIElementGetPid(element: AXUIElementRef, pid: *mut i32) -> i32;
    fn AXValueCreate(value_type: i32, value_ptr: *const c_void) -> AXValueRef;
    fn AXValueGetValue(value: AXValueRef, value_type: i32, value_ptr: *mut c_void) -> bool;
}

#[link(name = "objc")]
extern "C" {
    fn sel_registerName(name: *const c_char) -> *const c_void;
    fn objc_getClass(name: *const c_char) -> *const c_void;
    fn objc_msgSend();
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGGetDisplaysWithPoint(
        point: CGPoint,
        max_displays: u32,
        displays: *mut u32,
        matching_display_count: *mut u32,
    ) -> i32;
    fn CGDisplayBounds(display: u32) -> CGRect;
}

struct CfGuard(CFTypeRef);

impl CfGuard {
    fn new(ptr: CFTypeRef) -> Option<Self> {
        if ptr.is_null() {
            None
        } else {
            Some(Self(ptr))
        }
    }

    fn as_ptr(&self) -> CFTypeRef {
        self.0
    }
}

impl Drop for CfGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

fn make_cf_string(s: &str) -> Option<CfGuard> {
    let raw = unsafe {
        CFStringCreateWithBytes(
            ptr::null(),
            s.as_ptr(),
            s.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
            false,
        )
    };
    CfGuard::new(raw)
}

fn cf_string_to_rust(cf: CFTypeRef) -> Option<String> {
    if cf.is_null() || unsafe { CFGetTypeID(cf) != CFStringGetTypeID() } {
        return None;
    }
    let mut buf = [0 as c_char; 2048];
    let ok = unsafe {
        CFStringGetCString(
            cf,
            buf.as_mut_ptr(),
            buf.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
        )
    };
    if !ok {
        return None;
    }
    unsafe { CStr::from_ptr(buf.as_ptr()).to_str().ok().map(ToString::to_string) }
}

fn copy_attr(element: AXUIElementRef, attr_name: &str) -> Option<CfGuard> {
    let key = make_cf_string(attr_name)?;
    let mut out: CFTypeRef = ptr::null();
    let err = unsafe { AXUIElementCopyAttributeValue(element, key.as_ptr(), &mut out) };
    if err != K_AX_ERROR_SUCCESS {
        return None;
    }
    CfGuard::new(out)
}

fn copy_string_attr(element: AXUIElementRef, attr_name: &str) -> Option<String> {
    let val = copy_attr(element, attr_name)?;
    cf_string_to_rust(val.as_ptr())
}

fn copy_bool_attr(element: AXUIElementRef, attr_name: &str) -> Option<bool> {
    let val = copy_attr(element, attr_name)?;
    if unsafe { CFGetTypeID(val.as_ptr()) != CFBooleanGetTypeID() } {
        return None;
    }
    Some(unsafe { CFBooleanGetValue(val.as_ptr()) })
}

fn is_attr_settable(element: AXUIElementRef, attr_name: &str) -> bool {
    let Some(key) = make_cf_string(attr_name) else {
        return false;
    };
    let mut settable: u8 = 0;
    let err = unsafe { AXUIElementIsAttributeSettable(element, key.as_ptr(), &mut settable) };
    err == K_AX_ERROR_SUCCESS && settable != 0
}

fn monitor_bounds_at(point: CGPoint) -> Option<MonitorBounds> {
    let mut display_id: u32 = 0;
    let mut count: u32 = 0;
    let err = unsafe { CGGetDisplaysWithPoint(point, 1, &mut display_id, &mut count) };
    if err != 0 || count == 0 {
        return None;
    }
    let bounds = unsafe { CGDisplayBounds(display_id) };
    Some(MonitorBounds {
        x: bounds.origin.x.round() as i32,
        y: bounds.origin.y.round() as i32,
        width: bounds.size.width.round() as i32,
        height: bounds.size.height.round() as i32,
    })
}

pub fn check_accessibility_status() -> AccessibilityStatus {
    let granted = unsafe { AXIsProcessTrusted() };
    AccessibilityStatus {
        granted,
        can_request: !granted,
        platform: "macos".to_string(),
        detail: if granted {
            "macOS Accessibility access granted.".to_string()
        } else {
            "Enable Sber Whisper in System Settings → Privacy & Security → Accessibility."
                .to_string()
        },
    }
}

pub fn activate_application() {
    unsafe {
        let class = objc_getClass(b"NSApplication\0".as_ptr() as *const c_char);
        let sel_shared = sel_registerName(b"sharedApplication\0".as_ptr() as *const c_char);
        let send_obj: extern "C" fn(*const c_void, *const c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let app = send_obj(class, sel_shared);
        if app.is_null() {
            return;
        }

        let sel_responds =
            sel_registerName(b"respondsToSelector:\0".as_ptr() as *const c_char);
        let sel_activate = sel_registerName(b"activate\0".as_ptr() as *const c_char);
        let responds: extern "C" fn(*mut c_void, *const c_void, *const c_void) -> i8 =
            std::mem::transmute(objc_msgSend as *const ());
        if responds(app, sel_responds, sel_activate) != 0 {
            let send_void: extern "C" fn(*mut c_void, *const c_void) =
                std::mem::transmute(objc_msgSend as *const ());
            send_void(app, sel_activate);
        }

        let sel_ignoring =
            sel_registerName(b"activateIgnoringOtherApps:\0".as_ptr() as *const c_char);
        let send_bool: extern "C" fn(*mut c_void, *const c_void, i8) =
            std::mem::transmute(objc_msgSend as *const ());
        send_bool(app, sel_ignoring, 1);
    }
}

pub fn open_accessibility_settings() -> Result<(), String> {
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt as CFTypeRef];
        let values = [kCFBooleanTrue as CFTypeRef];
        if let Some(opts) = CfGuard::new(CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        )) {
            let _ = AXIsProcessTrustedWithOptions(opts.as_ptr());
        }
    }

    Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn()
        .map_err(|e| format!("failed to open macOS Accessibility settings: {e}"))?;
    Ok(())
}

pub fn configure_non_activating_window(window: &WebviewWindow) {
    let Ok(ns_window) = window.ns_window() else {
        return;
    };
    if ns_window.is_null() {
        return;
    }

    // NSWindowCollectionBehavior: CanJoinAllSpaces | Stationary | FullScreenAuxiliary.
    const COLLECTION_BEHAVIOR: usize = (1 << 0) | (1 << 4) | (1 << 8);
    // NSStatusWindowLevel (25) держит оверлей поверх обычных и полноэкранных окон.
    const FLOATING_LEVEL: isize = 25;
    const STYLE_MASK_NONACTIVATING_PANEL: usize = 1 << 7;

    unsafe {
        let send_bool: extern "C" fn(*mut c_void, *const c_void, i8) =
            std::mem::transmute(objc_msgSend as *const ());
        let send_usize: extern "C" fn(*mut c_void, *const c_void, usize) =
            std::mem::transmute(objc_msgSend as *const ());
        let send_isize: extern "C" fn(*mut c_void, *const c_void, isize) =
            std::mem::transmute(objc_msgSend as *const ());
        let send_is_kind: extern "C" fn(*mut c_void, *const c_void, *const c_void) -> i8 =
            std::mem::transmute(objc_msgSend as *const ());
        let send_get_usize: extern "C" fn(*mut c_void, *const c_void) -> usize =
            std::mem::transmute(objc_msgSend as *const ());

        let sel_hides = sel_registerName(b"setHidesOnDeactivate:\0".as_ptr() as *const c_char);
        send_bool(ns_window, sel_hides, 0);

        let sel_behavior = sel_registerName(b"setCollectionBehavior:\0".as_ptr() as *const c_char);
        send_usize(ns_window, sel_behavior, COLLECTION_BEHAVIOR);

        let sel_level = sel_registerName(b"setLevel:\0".as_ptr() as *const c_char);
        send_isize(ns_window, sel_level, FLOATING_LEVEL);

        let panel_cls = objc_getClass(b"NSPanel\0".as_ptr() as *const c_char);
        if !panel_cls.is_null() {
            let sel_is_kind = sel_registerName(b"isKindOfClass:\0".as_ptr() as *const c_char);
            if send_is_kind(ns_window, sel_is_kind, panel_cls) != 0 {
                let sel_mask = sel_registerName(b"styleMask\0".as_ptr() as *const c_char);
                let sel_set_mask = sel_registerName(b"setStyleMask:\0".as_ptr() as *const c_char);
                let current = send_get_usize(ns_window, sel_mask);
                send_usize(
                    ns_window,
                    sel_set_mask,
                    current | STYLE_MASK_NONACTIVATING_PANEL,
                );
            }
        }
    }
}

pub struct FocusPoller;

impl FocusPoller {
    pub fn new() -> Self {
        Self
    }

    pub(crate) fn query(&mut self) -> Option<FocusSample> {
        if !unsafe { AXIsProcessTrusted() } {
            return None;
        }

        let system_wide = CfGuard::new(unsafe { AXUIElementCreateSystemWide() })?;
        let focused = copy_attr(system_wide.as_ptr(), "AXFocusedUIElement")?;

        if copy_bool_attr(focused.as_ptr(), "AXEnabled") == Some(false) {
            return None;
        }

        let role = copy_string_attr(focused.as_ptr(), "AXRole").unwrap_or_default();
        let subrole = copy_string_attr(focused.as_ptr(), "AXSubrole").unwrap_or_default();
        let is_password = role == "AXSecureTextField" || subrole == "AXSecureTextField";

        let is_editable = match role.as_str() {
            "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox" => {
                is_attr_settable(focused.as_ptr(), "AXValue")
            }
            "AXSecureTextField" => true,
            "AXWebArea" | "AXGroup" => {
                copy_bool_attr(focused.as_ptr(), "AXEditable").unwrap_or(false)
            }
            _ => false,
        };

        let pos_attr = copy_attr(focused.as_ptr(), "AXPosition")?;
        let size_attr = copy_attr(focused.as_ptr(), "AXSize")?;

        let mut origin = CGPoint::default();
        let mut size = CGSize::default();
        let pos_ok = unsafe {
            AXValueGetValue(
                pos_attr.as_ptr(),
                K_AX_VALUE_TYPE_CGPOINT,
                &mut origin as *mut CGPoint as *mut c_void,
            )
        };
        let size_ok = unsafe {
            AXValueGetValue(
                size_attr.as_ptr(),
                K_AX_VALUE_TYPE_CGSIZE,
                &mut size as *mut CGSize as *mut c_void,
            )
        };
        if !pos_ok || !size_ok {
            return None;
        }

        let mut pid: i32 = 0;
        let _ = unsafe { AXUIElementGetPid(focused.as_ptr(), &mut pid) };
        let app_name = if pid > 0 {
            CfGuard::new(unsafe { AXUIElementCreateApplication(pid) })
                .and_then(|app_el| copy_string_attr(app_el.as_ptr(), "AXTitle"))
                .unwrap_or_default()
        } else {
            String::new()
        };

        let center = CGPoint {
            x: origin.x + size.width / 2.0,
            y: origin.y + size.height / 2.0,
        };
        let monitor = monitor_bounds_at(center);
        let input_rect = ScreenRect {
            x: origin.x.round() as i32,
            y: origin.y.round() as i32,
            width: size.width.round() as i32,
            height: size.height.round() as i32,
        };
        let caret = if is_editable && !is_password {
            copy_caret_rect(focused.as_ptr(), input_rect, &role)
        } else {
            None
        };

        Some(FocusSample {
            input: FocusedInput {
                rect: input_rect,
                caret,
                app_name,
                pid: pid.max(0) as u32,
                is_editable,
                is_password,
            },
            monitor,
            scale: 1.0,
        })
    }
}

fn is_usable_ax_rect(rect: CGRect, input_rect: ScreenRect, reject_wide: bool) -> bool {
    if !rect.origin.x.is_finite()
        || !rect.origin.y.is_finite()
        || !rect.size.width.is_finite()
        || !rect.size.height.is_finite()
        || rect.size.height < 1.0
        || rect.size.width < 0.0
    {
        return false;
    }
    if rect.origin.x == 0.0 && rect.origin.y == 0.0 && (input_rect.x > 64 || input_rect.y > 64) {
        return false;
    }
    if reject_wide && rect.size.width > 40.0 {
        return false;
    }
    let pad = 48.0;
    let in_x = rect.origin.x >= input_rect.x as f64 - pad
        && rect.origin.x <= (input_rect.x + input_rect.width) as f64 + pad;
    let in_y = rect.origin.y >= input_rect.y as f64 - pad
        && rect.origin.y <= (input_rect.y + input_rect.height) as f64 + pad;
    in_x && in_y
}

fn bounds_for_cf_range(element: AXUIElementRef, range: CFRange) -> Option<CGRect> {
    let range_val = CfGuard::new(unsafe {
        AXValueCreate(
            K_AX_VALUE_TYPE_CFRANGE,
            &range as *const CFRange as *const c_void,
        )
    })?;
    let attr_name = make_cf_string("AXBoundsForRange")?;
    let mut raw: CFTypeRef = ptr::null();
    let err = unsafe {
        AXUIElementCopyParameterizedAttributeValue(
            element,
            attr_name.as_ptr(),
            range_val.as_ptr(),
            &mut raw,
        )
    };
    if err != K_AX_ERROR_SUCCESS {
        return None;
    }
    let bounds_val = CfGuard::new(raw)?;
    let mut rect = CGRect::default();
    let ok = unsafe {
        AXValueGetValue(
            bounds_val.as_ptr(),
            K_AX_VALUE_TYPE_CGRECT,
            &mut rect as *mut CGRect as *mut c_void,
        )
    };
    ok.then_some(rect)
}

fn copy_string_for_cf_range(element: AXUIElementRef, range: CFRange) -> Option<String> {
    let range_val = CfGuard::new(unsafe {
        AXValueCreate(
            K_AX_VALUE_TYPE_CFRANGE,
            &range as *const CFRange as *const c_void,
        )
    })?;
    let attr_name = make_cf_string("AXStringForRange")?;
    let mut raw: CFTypeRef = ptr::null();
    let err = unsafe {
        AXUIElementCopyParameterizedAttributeValue(
            element,
            attr_name.as_ptr(),
            range_val.as_ptr(),
            &mut raw,
        )
    };
    if err != K_AX_ERROR_SUCCESS {
        return None;
    }
    let val = CfGuard::new(raw)?;
    cf_string_to_rust(val.as_ptr())
}

fn slice_utf16_prefix(s: &str, max_units: usize) -> String {
    let mut units = 0;
    let mut end_byte = 0;
    for (idx, ch) in s.char_indices() {
        let len = ch.len_utf16();
        if units + len > max_units {
            break;
        }
        units += len;
        end_byte = idx + ch.len_utf8();
    }
    s[..end_byte].to_string()
}

fn to_caret_screen_rect(rect: CGRect, use_right_edge: bool) -> ScreenRect {
    let x = if use_right_edge {
        rect.origin.x + rect.size.width
    } else {
        rect.origin.x
    };
    ScreenRect {
        x: x.round() as i32,
        y: rect.origin.y.round() as i32,
        width: 2,
        height: rect.size.height.max(20.0).round() as i32,
    }
}

fn copy_caret_rect(
    element: AXUIElementRef,
    input_rect: ScreenRect,
    role: &str,
) -> Option<ScreenRect> {
    // 1. Точные координаты через AXSelectedTextRange -> AXBoundsForRange
    // (с фолбэком на соседний символ для свёрнутых диапазонов length=0).
    let selected_range = copy_attr(element, "AXSelectedTextRange").and_then(|val| {
        let mut range = CFRange::default();
        let ok = unsafe {
            AXValueGetValue(
                val.as_ptr(),
                K_AX_VALUE_TYPE_CFRANGE,
                &mut range as *mut CFRange as *mut c_void,
            )
        };
        ok.then_some(range)
    });

    if let Some(range) = selected_range {
        if let Some(rect) = bounds_for_cf_range(element, range) {
            if is_usable_ax_rect(rect, input_rect, range.length == 0) {
                return Some(to_caret_screen_rect(rect, true));
            }
        }

        let caret_end = (range.location + range.length).max(0);
        if caret_end > 0 {
            let prev = CFRange {
                location: caret_end - 1,
                length: 1,
            };
            if let Some(rect) = bounds_for_cf_range(element, prev) {
                if is_usable_ax_rect(rect, input_rect, false) {
                    return Some(to_caret_screen_rect(rect, true));
                }
            }
        } else {
            let first = CFRange {
                location: 0,
                length: 1,
            };
            if let Some(rect) = bounds_for_cf_range(element, first) {
                if is_usable_ax_rect(rect, input_rect, false) {
                    return Some(to_caret_screen_rect(rect, false));
                }
            }
        }
    }

    // 2. WebKit / Chromium / Electron часто отдают каретку только через TextMarkerRange.
    if let Some(marker_range) = copy_attr(element, "AXSelectedTextMarkerRange") {
        if let Some(attr_name) = make_cf_string("AXBoundsForTextMarkerRange") {
            let mut raw: CFTypeRef = ptr::null();
            let err = unsafe {
                AXUIElementCopyParameterizedAttributeValue(
                    element,
                    attr_name.as_ptr(),
                    marker_range.as_ptr(),
                    &mut raw,
                )
            };
            if err == K_AX_ERROR_SUCCESS {
                if let Some(bounds_val) = CfGuard::new(raw) {
                    let mut rect = CGRect::default();
                    let ok = unsafe {
                        AXValueGetValue(
                            bounds_val.as_ptr(),
                            K_AX_VALUE_TYPE_CGRECT,
                            &mut rect as *mut CGRect as *mut c_void,
                        )
                    };
                    let has_selection = copy_string_attr(element, "AXSelectedText")
                        .is_some_and(|s| !s.is_empty());
                    if ok && is_usable_ax_rect(rect, input_rect, !has_selection) {
                        return Some(to_caret_screen_rect(rect, true));
                    }
                }
            }
        }
    }

    // 3. Однострочные поля без AXBoundsForRange (например, адресная строка Chrome):
    // оцениваем позицию каретки по тексту до индекса курсора, чтобы кнопка не улетала в правый край.
    let is_single_line = matches!(role, "AXTextField" | "AXSearchField" | "AXComboBox")
        || input_rect.height <= 60;
    if is_single_line {
        let text_before = if let Some(range) = selected_range {
            let end_utf16 = (range.location + range.length).max(0) as usize;
            if end_utf16 == 0 {
                Some(String::new())
            } else {
                copy_string_for_cf_range(
                    element,
                    CFRange {
                        location: 0,
                        length: end_utf16.min(256) as isize,
                    },
                )
                .or_else(|| {
                    copy_string_attr(element, "AXValue")
                        .map(|v| slice_utf16_prefix(&v, end_utf16))
                })
            }
        } else {
            copy_string_attr(element, "AXValue")
        };

        if let Some(prefix) = text_before {
            return estimate_single_line_caret_rect(input_rect, &prefix, 1.0);
        }
    }

    None
}
