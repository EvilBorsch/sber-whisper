use std::sync::OnceLock;

pub fn is_russian() -> bool {
    static RUSSIAN: OnceLock<bool> = OnceLock::new();
    *RUSSIAN.get_or_init(|| {
        sys_locale::get_locale().is_some_and(|locale| locale.to_lowercase().starts_with("ru"))
    })
}

pub fn tr(ru: &'static str, en: &'static str) -> &'static str {
    if is_russian() {
        ru
    } else {
        en
    }
}
