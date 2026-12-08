/// Sets the active application locale.
pub fn init_i18n(locale: &str) {
    let normalized = if locale.trim().is_empty() {
        "en"
    } else {
        locale.trim()
    };
    rust_i18n::set_locale(normalized);
}

#[cfg(test)]
mod tests {
    use rust_i18n::t;

    use super::init_i18n;

    #[test]
    fn test_english_locale_resolves_ui_keys() {
        init_i18n("en");
        assert_eq!(t!("app.title"), "Sektor");
        assert_eq!(t!("sidebar.explorer"), "Explorer");
        assert_eq!(t!("sidebar.snapshots"), "Storage");
        assert_eq!(t!("sidebar.volumes"), "Volumes");
        assert_eq!(t!("sidebar.choose_folder"), "Scan Folder...");
        assert_eq!(t!("explorer.rescan"), "Full Rescan");
        assert_eq!(t!("command.open_palette"), "Commands (Cmd+K)");
        assert_eq!(t!("theme.toggle"), "Toggle Theme");
        assert_eq!(
            t!("explorer.empty"),
            "Select a volume or folder from the sidebar to start scanning."
        );
        assert_eq!(
            t!("collector.empty"),
            "Collector empty — stage items to safely move them to Trash"
        );
        assert_eq!(t!("settings.title"), "Preferences");
        assert_eq!(t!("settings.cache_label"), "Index Cache");
        assert_eq!(t!("settings.cache_clear"), "Clear Cache");
    }
}
