use std::ffi::{c_char, c_void, CStr};
use std::path::Path;
use std::process::Command;
use std::ptr;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use objc2::rc::autoreleasepool;
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
use objc2::{msg_send, sel, ClassType, MainThreadMarker};
use objc2_app_kit::{
    NSApplication, NSPanel, NSRunningApplication, NSStatusWindowLevel, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use sber_whisper_core::{FocusedInput, MonitorBounds, ScreenRect};
use tauri::WebviewWindow;

use super::FocusSample;
use crate::i18n::tr;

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
const K_AX_VALUE_TYPE_CFRANGE: i32 = 4;

// Зависшее чужое приложение не должно останавливать слежение за фокусом.
const AX_TIMEOUT_SEC: f32 = 0.3;
// VS Code держит фокус в невидимом поле шириной 0, границы редактора есть только у его родителя.
const MIN_FIELD_WIDTH: f64 = 24.0;
const MAX_PARENT_STEPS: usize = 6;
// Chromium строит дерево доступности 1–3 секунды и может выключить его после простоя.
const WAKE_RETRY_INTERVAL: Duration = Duration::from_secs(5);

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
    fn AXUIElementSetAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> i32;
    fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, timeout_sec: f32) -> i32;
    fn AXUIElementIsAttributeSettable(
        element: AXUIElementRef,
        attribute: CFStringRef,
        settable: *mut u8,
    ) -> i32;
    fn AXUIElementGetPid(element: AXUIElementRef, pid: *mut i32) -> i32;
    fn AXValueGetValue(value: AXValueRef, value_type: i32, value_ptr: *mut c_void) -> bool;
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
    fn CGMainDisplayID() -> u32;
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
    unsafe {
        CStr::from_ptr(buf.as_ptr())
            .to_str()
            .ok()
            .map(ToString::to_string)
    }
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

pub fn accessibility_problem() -> Option<&'static str> {
    (!unsafe { AXIsProcessTrusted() }).then(|| {
        tr(
            "Включите Sber Whisper в Системных настройках → Конфиденциальность и безопасность → Универсальный доступ.",
            "Enable Sber Whisper in System Settings → Privacy & Security → Accessibility.",
        )
    })
}

pub fn activate_application() {
    if let Some(mtm) = MainThreadMarker::new() {
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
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

// Только NSPanel умеет принимать клики, не активируя приложение и не забирая фокус у поля ввода.
fn overlay_panel_class() -> &'static AnyClass {
    extern "C-unwind" fn never(_this: &AnyObject, _cmd: Sel) -> Bool {
        Bool::NO
    }

    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| {
        let mut builder = ClassBuilder::new(c"SberWhisperOverlayPanel", NSPanel::class())
            .expect("overlay panel class is registered once");
        // Это поле есть у класса окна Tauri. Подменить класс можно только на класс такого же размера.
        builder.add_ivar::<Bool>(c"focusable");
        unsafe {
            builder.add_method(
                sel!(canBecomeKeyWindow),
                never as extern "C-unwind" fn(_, _) -> _,
            );
            builder.add_method(
                sel!(canBecomeMainWindow),
                never as extern "C-unwind" fn(_, _) -> _,
            );
        }
        builder.register()
    })
}

fn ns_window(window: &WebviewWindow) -> Option<&NSWindow> {
    let raw = window.ns_window().ok()? as *const NSWindow;
    unsafe { raw.as_ref() }
}

pub fn configure_non_activating_window(window: &WebviewWindow) {
    let Some(ns_window) = ns_window(window) else {
        return;
    };
    // Tauri создаёт обычный NSWindow, поэтому подменяем класс уже созданного окна.
    unsafe { AnyObject::set_class(ns_window, overlay_panel_class()) };
    ns_window.setStyleMask(ns_window.styleMask() | NSWindowStyleMask::NonactivatingPanel);
    // Флаг стиля система читает только при создании окна. Без этого вызова клик активировал бы наше приложение,
    // и вставка ушла бы мимо поля.
    let _: () = unsafe { msg_send![ns_window, _setPreventsActivation: true] };
    ns_window.setHidesOnDeactivate(false);
    ns_window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    ns_window.setLevel(NSStatusWindowLevel);
}

// Меняет положение и размер одним вызовом, чтобы растущая влево кнопка не дёргалась.
pub fn set_window_frame(window: &WebviewWindow, frame: ScreenRect) {
    let Some(ns_window) = ns_window(window) else {
        return;
    };
    // В AppKit начало координат в левом нижнем углу главного экрана.
    let main_height = unsafe { CGDisplayBounds(CGMainDisplayID()) }.size.height;
    let origin = NSPoint::new(
        frame.x as f64,
        main_height - (frame.y + frame.height) as f64,
    );
    let size = NSSize::new(frame.width as f64, frame.height as f64);
    ns_window.setFrame_display(NSRect::new(origin, size), true);
}

// У всех браузеров на Chromium и у Electron движок лежит в «<Имя> Framework.framework».
fn is_chromium(app: &NSRunningApplication) -> bool {
    let Some(bundle) = app.bundleURL().and_then(|url| url.path()) else {
        return false;
    };
    let frameworks = Path::new(&bundle.to_string()).join("Contents/Frameworks");
    std::fs::read_dir(frameworks).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(" Framework.framework")
        })
    })
}

fn copy_ax_value<T: Default>(
    element: AXUIElementRef,
    attr_name: &str,
    value_type: i32,
) -> Option<T> {
    let raw = copy_attr(element, attr_name)?;
    let mut value = T::default();
    let ok = unsafe {
        AXValueGetValue(
            raw.as_ptr(),
            value_type,
            &mut value as *mut T as *mut c_void,
        )
    };
    ok.then_some(value)
}

fn element_rect(element: AXUIElementRef) -> Option<CGRect> {
    Some(CGRect {
        origin: copy_ax_value(element, "AXPosition", K_AX_VALUE_TYPE_CGPOINT)?,
        size: copy_ax_value(element, "AXSize", K_AX_VALUE_TYPE_CGSIZE)?,
    })
}

// Границы поля, видимые пользователю: у длинного документа низ поля может быть далеко за краем окна.
fn visible_field_rect(focused: AXUIElementRef) -> Option<CGRect> {
    let mut rect = element_rect(focused)?;
    let mut parent = copy_attr(focused, "AXParent");
    for _ in 0..MAX_PARENT_STEPS {
        if rect.size.width >= MIN_FIELD_WIDTH {
            break;
        }
        let element = parent?;
        rect = element_rect(element.as_ptr())?;
        parent = copy_attr(element.as_ptr(), "AXParent");
    }

    let window = copy_attr(focused, "AXWindow").and_then(|window| element_rect(window.as_ptr()));
    let Some(window) = window else {
        return Some(rect);
    };
    let left = rect.origin.x.max(window.origin.x);
    let top = rect.origin.y.max(window.origin.y);
    let right = (rect.origin.x + rect.size.width).min(window.origin.x + window.size.width);
    let bottom = (rect.origin.y + rect.size.height).min(window.origin.y + window.size.height);
    (right > left && bottom > top).then_some(CGRect {
        origin: CGPoint { x: left, y: top },
        size: CGSize {
            width: right - left,
            height: bottom - top,
        },
    })
}

pub struct FocusPoller {
    system_wide: Option<CfGuard>,
    last_wake: Option<(i32, Instant)>,
}

impl FocusPoller {
    pub fn new() -> Self {
        let system_wide = CfGuard::new(unsafe { AXUIElementCreateSystemWide() });
        if let Some(element) = &system_wide {
            // Таймаут на общесистемном элементе действует на все запросы процесса.
            unsafe { AXUIElementSetMessagingTimeout(element.as_ptr(), AX_TIMEOUT_SEC) };
        }
        Self {
            system_wide,
            last_wake: None,
        }
    }

    pub(crate) fn query(&mut self) -> Option<FocusSample> {
        if !unsafe { AXIsProcessTrusted() } {
            return None;
        }

        let focused = self.focused_element()?;
        let focused = focused.as_ptr();
        if copy_bool_attr(focused, "AXEnabled") == Some(false) {
            return None;
        }

        let role = copy_string_attr(focused, "AXRole").unwrap_or_default();
        let is_password = role == "AXSecureTextField"
            || copy_string_attr(focused, "AXSubrole").as_deref() == Some("AXSecureTextField");
        let is_text_role = matches!(
            role.as_str(),
            "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox" | "AXWebArea" | "AXGroup"
        );
        let is_editable = is_text_role && is_attr_settable(focused, "AXValue");

        let own_origin: CGPoint = copy_ax_value(focused, "AXPosition", K_AX_VALUE_TYPE_CGPOINT)?;
        let rect = visible_field_rect(focused)?;
        let selection: CFRange =
            copy_ax_value(focused, "AXSelectedTextRange", K_AX_VALUE_TYPE_CFRANGE)
                .unwrap_or_default();
        // Скрытое поле VS Code пустое, но ездит за курсором, поэтому учитываем и его положение.
        let cursor = (
            selection.location as i64 + (own_origin.x - rect.origin.x).round() as i64,
            selection.length as i64 + (own_origin.y - rect.origin.y).round() as i64,
        );

        let mut pid: i32 = 0;
        unsafe { AXUIElementGetPid(focused, &mut pid) };
        let app_name = CfGuard::new(unsafe { AXUIElementCreateApplication(pid) })
            .and_then(|app| copy_string_attr(app.as_ptr(), "AXTitle"))
            .unwrap_or_default();

        Some(FocusSample {
            input: FocusedInput {
                rect: ScreenRect {
                    x: rect.origin.x.round() as i32,
                    y: rect.origin.y.round() as i32,
                    width: rect.size.width.round() as i32,
                    height: rect.size.height.round() as i32,
                },
                cursor: Some(cursor),
                app_name,
                pid: pid as u32,
                is_editable,
                is_password,
            },
            monitor: monitor_bounds_at(CGPoint {
                x: rect.origin.x + rect.size.width / 2.0,
                y: rect.origin.y + rect.size.height / 2.0,
            }),
            scale: 1.0,
        })
    }

    // Chrome и Electron не отвечают на общесистемный запрос фокуса, поэтому спрашиваем активное приложение напрямую.
    fn focused_element(&mut self) -> Option<CfGuard> {
        autoreleasepool(|_| {
            let frontmost = NSWorkspace::sharedWorkspace().frontmostApplication()?;
            let pid = frontmost.processIdentifier();
            let app = CfGuard::new(unsafe { AXUIElementCreateApplication(pid) })?;
            if let Some(focused) = copy_attr(app.as_ptr(), "AXFocusedUIElement") {
                return Some(focused);
            }

            let recently_woken = self
                .last_wake
                .is_some_and(|(woken, at)| woken == pid && at.elapsed() < WAKE_RETRY_INTERVAL);
            if !recently_woken && is_chromium(&frontmost) {
                wake_chromium_accessibility(app.as_ptr());
                self.last_wake = Some((pid, Instant::now()));
            }

            // Поле Spotlight и других панелей поверх окон не принадлежит активному приложению.
            copy_attr(self.system_wide.as_ref()?.as_ptr(), "AXFocusedUIElement")
        })
    }
}

// Chromium строит дерево доступности только по просьбе: Electron — по своему атрибуту, браузеры — по системному.
fn wake_chromium_accessibility(app: AXUIElementRef) {
    for attr_name in ["AXManualAccessibility", "AXEnhancedUserInterface"] {
        let Some(key) = make_cf_string(attr_name) else {
            return;
        };
        let err = unsafe { AXUIElementSetAttributeValue(app, key.as_ptr(), kCFBooleanTrue) };
        if err == K_AX_ERROR_SUCCESS {
            return;
        }
    }
}
