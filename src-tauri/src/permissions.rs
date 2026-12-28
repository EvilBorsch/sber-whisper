use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub struct PermissionsStatus {
    pub platform: &'static str,
    pub accessibility: bool,
    pub accessibility_problem: Option<&'static str>,
    pub microphone: bool,
    pub wayland: bool,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Accessibility,
    Microphone,
}

pub fn check_permissions_status() -> PermissionsStatus {
    let accessibility_problem = crate::accessibility::accessibility_problem();
    PermissionsStatus {
        platform: std::env::consts::OS,
        accessibility: accessibility_problem.is_none(),
        accessibility_problem,
        #[cfg(target_os = "macos")]
        microphone: macos::microphone_granted(),
        #[cfg(not(target_os = "macos"))]
        microphone: true,
        #[cfg(target_os = "linux")]
        wayland: crate::paste::is_wayland_session(),
        #[cfg(not(target_os = "linux"))]
        wayland: false,
    }
}

impl Permission {
    pub fn request(self) -> Result<(), String> {
        match self {
            Self::Accessibility => crate::accessibility::open_accessibility_settings(),
            #[cfg(target_os = "macos")]
            Self::Microphone => macos::request_microphone(),
            #[cfg(not(target_os = "macos"))]
            Self::Microphone => Ok(()),
        }
    }

    // Удаляет запись о доступе. Нужна, когда macOS помнит прежнюю подпись приложения:
    // переключатель в настройках включён, но доступа нет.
    #[cfg(target_os = "macos")]
    pub fn reset(self, bundle_id: &str) -> Result<(), String> {
        let service = match self {
            Self::Accessibility => "Accessibility",
            Self::Microphone => "Microphone",
        };
        macos::run("tccutil", &["reset", service, bundle_id])
    }

    #[cfg(not(target_os = "macos"))]
    pub fn reset(self, _bundle_id: &str) -> Result<(), String> {
        Ok(())
    }
}

// Показывает приложение в Finder: оттуда его можно перетащить в список доступов.
#[cfg(target_os = "macos")]
pub fn reveal_app() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bundle = exe
        .ancestors()
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .unwrap_or(&exe);
    macos::run("open", &["-R", &bundle.to_string_lossy()])
}

#[cfg(not(target_os = "macos"))]
pub fn reveal_app() -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "macos")]
mod macos {
    use std::process::Command;

    use block2::RcBlock;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};

    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {
        static AVMediaTypeAudio: *const AnyObject;
    }

    const STATUS_NOT_DETERMINED: isize = 0;
    const STATUS_AUTHORIZED: isize = 3;

    fn authorization_status() -> isize {
        unsafe {
            msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio]
        }
    }

    pub fn microphone_granted() -> bool {
        authorization_status() == STATUS_AUTHORIZED
    }

    // Системный диалог macOS показывает один раз, дальше доступ меняется только в настройках.
    pub fn request_microphone() -> Result<(), String> {
        if authorization_status() == STATUS_NOT_DETERMINED {
            let completion = RcBlock::new(|_granted: Bool| {});
            unsafe {
                let _: () = msg_send![
                    class!(AVCaptureDevice),
                    requestAccessForMediaType: AVMediaTypeAudio,
                    completionHandler: &*completion
                ];
            }
            return Ok(());
        }
        run(
            "open",
            &["x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"],
        )
    }

    pub fn run(program: &str, args: &[&str]) -> Result<(), String> {
        let output = Command::new(program)
            .args(args)
            .output()
            .map_err(|e| format!("failed to run {program}: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "{program} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }
}
