use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VALID_LANGUAGE_MODES: &[&str] = &["auto", "ru", "en"];
pub const VALID_MODEL_VARIANTS: &[&str] = &["gigaam-v4-e2e-rnnt", "gigaam-v4-e2e-ctc"];
pub const VALID_QUANTIZATIONS: &[&str] = &["int8", "fp32", "fp16"];
pub const VALID_APPEARANCES: &[&str] = &["system", "light", "dark"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub hotkey: String,
    pub popup_timeout_sec: u64,
    pub model_keepalive_min: u64,
    pub auto_launch: bool,
    pub auto_update: bool,
    pub language_mode: String,
    pub model_variant: String,
    pub quantization: String,
    pub clean_fillers: bool,
    pub input_trigger_enabled: bool,
    pub input_trigger_ignored_apps: Vec<String>,
    pub input_device: Option<String>,
    pub appearance: String,
    pub theme: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        #[cfg(target_os = "macos")]
        let default_hotkey = "Cmd+G".to_string();
        #[cfg(not(target_os = "macos"))]
        let default_hotkey = "Ctrl+G".to_string();

        Self {
            hotkey: default_hotkey,
            popup_timeout_sec: 10,
            model_keepalive_min: 5,
            auto_launch: true,
            auto_update: true,
            language_mode: "auto".to_string(),
            model_variant: "gigaam-v4-e2e-rnnt".to_string(),
            quantization: "int8".to_string(),
            clean_fillers: true,
            input_trigger_enabled: true,
            input_trigger_ignored_apps: Vec::new(),
            input_device: None,
            appearance: "system".to_string(),
            theme: "apple_glass".to_string(),
        }
    }
}

pub fn validate_settings(settings: &AppSettings) -> Result<(), String> {
    if settings.hotkey.trim().is_empty() {
        return Err("hotkey cannot be empty".to_string());
    }
    if settings.popup_timeout_sec == 0 || settings.popup_timeout_sec > 120 {
        return Err("popup timeout must be between 1 and 120 seconds".to_string());
    }
    if settings.model_keepalive_min == 0 || settings.model_keepalive_min > 240 {
        return Err("model keepalive must be between 1 and 240 minutes".to_string());
    }
    if !VALID_LANGUAGE_MODES.contains(&settings.language_mode.as_str()) {
        return Err(format!(
            "unsupported language_mode '{}'; expected one of: {}",
            settings.language_mode,
            VALID_LANGUAGE_MODES.join(", ")
        ));
    }
    if !VALID_MODEL_VARIANTS.contains(&settings.model_variant.as_str()) {
        return Err(format!(
            "unsupported model_variant '{}'; expected one of: {}",
            settings.model_variant,
            VALID_MODEL_VARIANTS.join(", ")
        ));
    }
    if !VALID_QUANTIZATIONS.contains(&settings.quantization.as_str()) {
        return Err(format!(
            "unsupported quantization '{}'; expected one of: {}",
            settings.quantization,
            VALID_QUANTIZATIONS.join(", ")
        ));
    }
    if !VALID_APPEARANCES.contains(&settings.appearance.as_str()) {
        return Err(format!(
            "unsupported appearance '{}'; expected one of: {}",
            settings.appearance,
            VALID_APPEARANCES.join(", ")
        ));
    }
    Ok(())
}

// Разбирает JSON настроек с обратной совместимостью со старыми полями hotkey_windows / hotkey_macos.
pub fn parse_settings_json(raw: &str) -> AppSettings {
    let Ok(mut value) = serde_json::from_str::<Value>(raw) else {
        return AppSettings::default();
    };

    if let Some(obj) = value.as_object_mut() {
        let missing_hotkey = obj
            .get("hotkey")
            .and_then(Value::as_str)
            .map(|s| s.trim().is_empty())
            .unwrap_or(true);

        if missing_hotkey {
            let legacy = pick_legacy_hotkey(obj);
            if let Some(hk) = legacy {
                obj.insert("hotkey".to_string(), Value::String(hk));
            } else {
                obj.remove("hotkey");
            }
        }
    }

    let defaults = AppSettings::default();
    let mut settings =
        serde_json::from_value::<AppSettings>(value).unwrap_or_else(|_| defaults.clone());
    if settings.hotkey.trim().is_empty() {
        settings.hotkey = defaults.hotkey;
    }
    if settings.popup_timeout_sec == 0 || settings.popup_timeout_sec > 120 {
        settings.popup_timeout_sec = defaults.popup_timeout_sec;
    }
    if settings.model_keepalive_min == 0 || settings.model_keepalive_min > 240 {
        settings.model_keepalive_min = defaults.model_keepalive_min;
    }
    if !VALID_LANGUAGE_MODES.contains(&settings.language_mode.as_str()) {
        settings.language_mode = defaults.language_mode;
    }
    if !VALID_MODEL_VARIANTS.contains(&settings.model_variant.as_str()) {
        settings.model_variant = defaults.model_variant;
    }
    if !VALID_QUANTIZATIONS.contains(&settings.quantization.as_str()) {
        settings.quantization = defaults.quantization;
    }
    if !VALID_APPEARANCES.contains(&settings.appearance.as_str()) {
        settings.appearance = defaults.appearance;
    }
    settings
}

fn pick_legacy_hotkey(obj: &serde_json::Map<String, Value>) -> Option<String> {
    #[cfg(target_os = "macos")]
    let keys = ["hotkey_macos", "hotkey_windows"];
    #[cfg(not(target_os = "macos"))]
    let keys = ["hotkey_windows", "hotkey_macos"];

    for key in keys {
        if let Some(s) = obj.get(key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_are_valid() {
        let settings = AppSettings::default();
        assert!(validate_settings(&settings).is_ok());
        assert_eq!(settings.popup_timeout_sec, 10);
        assert_eq!(settings.model_keepalive_min, 5);
        assert_eq!(settings.language_mode, "auto");
        assert_eq!(settings.model_variant, "gigaam-v4-e2e-rnnt");
        assert_eq!(settings.quantization, "int8");
        assert!(settings.clean_fillers);
        assert!(settings.input_trigger_enabled);
        assert!(settings.input_trigger_ignored_apps.is_empty());
        assert!(settings.input_device.is_none());
        assert_eq!(settings.appearance, "system");
        assert_eq!(settings.theme, "apple_glass");
    }

    #[test]
    fn parses_legacy_v03_settings_with_missing_new_fields() {
        let raw = r#"{
            "hotkey": "Alt+Space",
            "popup_timeout_sec": 15,
            "model_keepalive_min": 10,
            "auto_launch": true,
            "language_mode": "ru",
            "theme": "siri_aurora"
        }"#;

        let parsed = parse_settings_json(raw);
        assert_eq!(parsed.hotkey, "Alt+Space");
        assert_eq!(parsed.popup_timeout_sec, 15);
        assert_eq!(parsed.model_keepalive_min, 10);
        assert!(parsed.auto_launch);
        assert!(parsed.auto_update);
        assert_eq!(parsed.language_mode, "ru");
        assert_eq!(parsed.theme, "siri_aurora");
        assert_eq!(parsed.model_variant, "gigaam-v4-e2e-rnnt");
        assert_eq!(parsed.quantization, "int8");
        assert!(parsed.clean_fillers);
        assert!(parsed.input_trigger_enabled);
        assert_eq!(parsed.appearance, "system");
        assert!(validate_settings(&parsed).is_ok());
    }

    #[test]
    fn parses_legacy_platform_hotkey_fallback() {
        let raw = r#"{
            "hotkey_windows": "Ctrl+Shift+D",
            "hotkey_macos": "Cmd+Shift+D",
            "popup_timeout_sec": 8
        }"#;

        let parsed = parse_settings_json(raw);
        #[cfg(target_os = "macos")]
        assert_eq!(parsed.hotkey, "Cmd+Shift+D");
        #[cfg(not(target_os = "macos"))]
        assert_eq!(parsed.hotkey, "Ctrl+Shift+D");
        assert_eq!(parsed.popup_timeout_sec, 8);
    }

    #[test]
    fn malformed_json_falls_back_to_default() {
        let parsed = parse_settings_json("{ not valid json");
        assert_eq!(parsed, AppSettings::default());
    }

    #[test]
    fn sanitizes_out_of_range_and_invalid_enum_fields_to_defaults() {
        let raw = r#"{
            "hotkey": "Alt+Space",
            "popup_timeout_sec": 0,
            "model_keepalive_min": 999,
            "language_mode": "fr",
            "model_variant": "legacy-v1",
            "quantization": "q4",
            "appearance": "neon",
            "clean_fillers": false
        }"#;

        let parsed = parse_settings_json(raw);
        let defaults = AppSettings::default();
        assert_eq!(parsed.hotkey, "Alt+Space");
        assert!(!parsed.clean_fillers);
        assert_eq!(parsed.popup_timeout_sec, defaults.popup_timeout_sec);
        assert_eq!(parsed.model_keepalive_min, defaults.model_keepalive_min);
        assert_eq!(parsed.language_mode, defaults.language_mode);
        assert_eq!(parsed.model_variant, defaults.model_variant);
        assert_eq!(parsed.quantization, defaults.quantization);
        assert_eq!(parsed.appearance, defaults.appearance);
        assert!(validate_settings(&parsed).is_ok());
    }

    #[test]
    fn validates_boundaries_and_enum_fields() {
        let mut s = AppSettings::default();
        s.hotkey = "   ".to_string();
        assert!(validate_settings(&s).is_err());

        let mut s = AppSettings::default();
        s.popup_timeout_sec = 0;
        assert!(validate_settings(&s).is_err());
        s.popup_timeout_sec = 121;
        assert!(validate_settings(&s).is_err());

        let mut s = AppSettings::default();
        s.model_keepalive_min = 0;
        assert!(validate_settings(&s).is_err());
        s.model_keepalive_min = 241;
        assert!(validate_settings(&s).is_err());

        let mut s = AppSettings::default();
        s.language_mode = "de".to_string();
        assert!(validate_settings(&s).is_err());

        let mut s = AppSettings::default();
        s.model_variant = "gigaam-v3".to_string();
        assert!(validate_settings(&s).is_err());

        let mut s = AppSettings::default();
        s.quantization = "q4".to_string();
        assert!(validate_settings(&s).is_err());

        let mut s = AppSettings::default();
        s.appearance = "neon".to_string();
        assert!(validate_settings(&s).is_err());
    }
}
