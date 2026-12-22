use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionsStatus {
    pub platform: String,
    pub accessibility: bool,
    pub microphone: bool,
}

pub fn check_permissions_status() -> PermissionsStatus {
    let platform = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    };
    let accessibility = crate::accessibility::check_accessibility_status().granted;
    #[cfg(target_os = "macos")]
    let microphone = macos::microphone_granted();
    #[cfg(not(target_os = "macos"))]
    let microphone = true;

    PermissionsStatus {
        platform: platform.to_string(),
        accessibility,
        microphone,
    }
}

pub fn open_microphone_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::open_microphone_settings()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{c_char, c_void};
    use std::process::Command;

    use block2::RcBlock;

    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {
        static AVMediaTypeAudio: *const c_void;
    }

    #[link(name = "objc")]
    extern "C" {
        fn sel_registerName(name: *const c_char) -> *const c_void;
        fn objc_getClass(name: *const c_char) -> *const c_void;
        fn objc_msgSend();
    }

    const AV_AUTHORIZATION_STATUS_NOT_DETERMINED: isize = 0;
    const AV_AUTHORIZATION_STATUS_AUTHORIZED: isize = 3;

    fn authorization_status() -> isize {
        unsafe {
            let class = objc_getClass(b"AVCaptureDevice\0".as_ptr() as *const c_char);
            let selector = sel_registerName(
                b"authorizationStatusForMediaType:\0".as_ptr() as *const c_char,
            );
            let send: extern "C" fn(*const c_void, *const c_void, *const c_void) -> isize =
                std::mem::transmute(objc_msgSend as *const ());
            send(class, selector, AVMediaTypeAudio)
        }
    }

    pub fn microphone_granted() -> bool {
        authorization_status() == AV_AUTHORIZATION_STATUS_AUTHORIZED
    }

    pub fn open_microphone_settings() -> Result<(), String> {
        if authorization_status() == AV_AUTHORIZATION_STATUS_NOT_DETERMINED {
            request_microphone_access();
            return Ok(());
        }
        Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
            .spawn()
            .map_err(|e| format!("failed to open macOS Microphone settings: {e}"))?;
        Ok(())
    }

    fn request_microphone_access() {
        unsafe {
            let class = objc_getClass(b"AVCaptureDevice\0".as_ptr() as *const c_char);
            let selector = sel_registerName(
                b"requestAccessForMediaType:completionHandler:\0".as_ptr() as *const c_char,
            );
            let completion = RcBlock::new(|_granted: i8| {});
            let send: extern "C" fn(
                *const c_void,
                *const c_void,
                *const c_void,
                *const c_void,
            ) = std::mem::transmute(objc_msgSend as *const ());
            send(
                class,
                selector,
                AVMediaTypeAudio,
                RcBlock::as_ptr(&completion) as *const c_void,
            );
        }
    }
}
