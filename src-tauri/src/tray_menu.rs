use std::ffi::{c_char, c_void};
use std::ptr;
use std::sync::OnceLock;

use tauri::AppHandle;

use crate::show_settings_window;

type CFTypeRef = *const c_void;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CFTypeRef);
    fn CFStringCreateWithBytes(
        alloc: CFTypeRef,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external_representation: bool,
    ) -> CFTypeRef;
}

#[link(name = "objc")]
extern "C" {
    fn sel_registerName(name: *const c_char) -> *const c_void;
    fn objc_getClass(name: *const c_char) -> *const c_void;
    fn objc_msgSend();
    fn objc_allocateClassPair(
        superclass: *const c_void,
        name: *const c_char,
        extra_bytes: usize,
    ) -> *const c_void;
    fn class_addMethod(
        class: *const c_void,
        name: *const c_void,
        imp: *const c_void,
        types: *const c_char,
    ) -> bool;
    fn objc_registerClassPair(class: *const c_void);
}

static APP: OnceLock<AppHandle> = OnceLock::new();
static STATUS_ITEM: OnceLock<usize> = OnceLock::new();

fn sel(name: &[u8]) -> *const c_void {
    debug_assert_eq!(name.last(), Some(&0));
    unsafe { sel_registerName(name.as_ptr() as *const c_char) }
}

fn send_obj0(obj: *const c_void, selector: *const c_void) -> *mut c_void {
    let send: extern "C" fn(*const c_void, *const c_void) -> *mut c_void =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    send(obj, selector)
}

fn send_void1(obj: *const c_void, selector: *const c_void, arg: *const c_void) {
    let send: extern "C" fn(*const c_void, *const c_void, *const c_void) =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    send(obj, selector, arg);
}

fn send_isize1(obj: *const c_void, selector: *const c_void, arg: isize) {
    let send: extern "C" fn(*const c_void, *const c_void, isize) =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    send(obj, selector, arg);
}

fn send_isize0(obj: *const c_void, selector: *const c_void) -> isize {
    let send: extern "C" fn(*const c_void, *const c_void) -> isize =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    send(obj, selector)
}

fn make_nsstring(value: &str) -> CFTypeRef {
    unsafe {
        CFStringCreateWithBytes(
            ptr::null(),
            value.as_ptr(),
            value.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
            false,
        )
    }
}

extern "C" fn on_menu_action(_this: *mut c_void, _cmd: *const c_void, sender: *mut c_void) {
    let tag = send_isize0(sender, sel(b"tag\0"));
    let Some(app) = APP.get() else {
        return;
    };
    match tag {
        1 => {
            let _ = show_settings_window(app);
        }
        2 => app.exit(0),
        _ => {}
    }
}

fn menu_target() -> *mut c_void {
    static TARGET: OnceLock<usize> = OnceLock::new();
    *TARGET.get_or_init(|| unsafe {
        let nsobject = objc_getClass(b"NSObject\0".as_ptr() as *const c_char);
        let class = objc_allocateClassPair(
            nsobject,
            b"SberWhisperTrayMenuTarget\0".as_ptr() as *const c_char,
            0,
        );
        class_addMethod(
            class,
            sel(b"handleTrayMenuAction:\0"),
            on_menu_action as *const c_void,
            b"v@:@\0".as_ptr() as *const c_char,
        );
        objc_registerClassPair(class);

        let instance = send_obj0(class, sel(b"alloc\0"));
        send_obj0(instance, sel(b"init\0")) as usize
    }) as *mut c_void
}

pub fn init(app: &AppHandle, status_item: usize) {
    let _ = APP.set(app.clone());
    let _ = STATUS_ITEM.set(status_item);
}

// Показывает нативное контекстное меню по правому клику на иконку в menu bar.
pub fn show_context_menu() {
    let Some(&status_item) = STATUS_ITEM.get() else {
        return;
    };
    let status_item = status_item as *mut c_void;
    let target = menu_target();

    unsafe {
        let menu_class = objc_getClass(b"NSMenu\0".as_ptr() as *const c_char);
        let menu = send_obj0(send_obj0(menu_class, sel(b"alloc\0")), sel(b"init\0"));
        let item_class = objc_getClass(b"NSMenuItem\0".as_ptr() as *const c_char);
        let init_item = sel(b"initWithTitle:action:keyEquivalent:\0");
        let action = sel(b"handleTrayMenuAction:\0");
        let empty = make_nsstring("");
        let get_init_item: extern "C" fn(
            *const c_void,
            *const c_void,
            *const c_void,
            *const c_void,
            *const c_void,
        ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());

        for (title, tag) in [("Settings", 1isize), ("Quit", 2isize)] {
            let ns_title = make_nsstring(title);
            let item = get_init_item(
                send_obj0(item_class, sel(b"alloc\0")),
                init_item,
                ns_title,
                action,
                empty,
            );
            send_isize1(item, sel(b"setTag:\0"), tag);
            send_void1(item, sel(b"setTarget:\0"), target);
            send_void1(menu, sel(b"addItem:\0"), item);
            CFRelease(ns_title);
            CFRelease(item);
        }
        CFRelease(empty);

        let button = send_obj0(status_item, sel(b"button\0"));
        let popup: extern "C" fn(
            *mut c_void,
            *const c_void,
            *const c_void,
            CGPoint,
            *const c_void,
        ) -> i8 = std::mem::transmute(objc_msgSend as *const ());
        popup(
            menu,
            sel(b"popUpMenuPositioningItem:atLocation:inView:\0"),
            ptr::null(),
            CGPoint { x: 0.0, y: 0.0 },
            button,
        );
        CFRelease(menu);
    }
}
