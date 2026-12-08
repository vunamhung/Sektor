/// Sets the active application locale.
pub fn init_i18n(locale: &str) {
    let normalized = if locale.trim().is_empty() {
        "en"
    } else {
        locale.trim()
    };
    rust_i18n::set_locale(normalized);
}
