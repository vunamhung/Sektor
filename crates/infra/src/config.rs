use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;
use sektor_core::{AppConfig, CoreError};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
static SAVE_LOCK: Mutex<()> = Mutex::new(());

/// Manages reading and writing [`AppConfig`] as TOML on disk.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    /// Creates a new store pointing at `path`.
    #[must_use]
    pub const fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Returns the platform-standard configuration file path for `app_name`.
    #[must_use]
    pub fn default_config_path(app_name: &str) -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(app_name)
            .join("config.toml")
    }

    /// Loads config from disk, returning [`AppConfig::default`] if the file does not exist.
    pub fn load(&self) -> Result<AppConfig, CoreError> {
        let raw = match fs::read_to_string(&self.path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(AppConfig::default());
            }
            Err(err) => return Err(CoreError::Config(format!("failed to read config: {err}"))),
        };
        let mut cfg: AppConfig = toml::from_str(&raw)
            .map_err(|err| CoreError::Config(format!("invalid config format: {err}")))?;
        cfg.window = cfg.window.clamped();
        Ok(cfg)
    }

    /// Persists config atomically to disk, creating parent directories if needed.
    pub fn save(&self, cfg: &AppConfig) -> Result<(), CoreError> {
        let _guard = SAVE_LOCK.lock();
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .map_err(|err| CoreError::Config(format!("failed to create config dir: {err}")))?;
        }
        let encoded = toml::to_string_pretty(cfg)
            .map_err(|err| CoreError::Config(format!("failed to serialize config: {err}")))?;

        let file_name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.toml");
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let tmp_path = self
            .path
            .with_file_name(format!(".{file_name}.{pid}.{seq}.tmp"));

        fs::write(&tmp_path, encoded)
            .map_err(|err| CoreError::Config(format!("failed to write temp config: {err}")))?;
        if let Err(err) = fs::rename(&tmp_path, &self.path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(CoreError::Config(format!(
                "failed to replace config: {err}"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sektor_core::{SizeUnit, ThemePreference, WindowGeometry};

    #[test]
    fn test_load_missing_config_returns_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(dir.path().join("missing.toml"));
        let loaded = store.load().expect("missing config should return defaults");
        assert_eq!(loaded, AppConfig::default());
    }

    #[test]
    fn test_load_corrupted_config_returns_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("bad.toml");
        fs::write(&path, "theme = [invalid toml").expect("write bad toml");

        let store = ConfigStore::new(path);
        let result = store.load();
        assert!(matches!(result, Err(CoreError::Config(_))));
    }

    #[test]
    fn test_save_and_load_config_roundtrip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(dir.path().join("nested/config.toml"));
        let cfg = AppConfig {
            theme: ThemePreference::Dark,
            size_unit: SizeUnit::Binary,
            locale: "en".to_owned(),
            window: WindowGeometry {
                width: 1280.0,
                height: 800.0,
            },
            last_root: Some("/Users/demo".to_owned()),
        };

        store.save(&cfg).expect("save config");
        let loaded = store.load().expect("load config");
        assert_eq!(loaded, cfg);
    }

    #[test]
    fn test_concurrent_saves_are_serialized() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(dir.path().join("concurrent/config.toml"));

        std::thread::scope(|scope| {
            for idx in 0..8 {
                let store = store.clone();
                scope.spawn(move || {
                    let cfg = AppConfig {
                        locale: format!("loc-{idx}"),
                        ..AppConfig::default()
                    };
                    store.save(&cfg).expect("concurrent save must succeed");
                });
            }
        });

        let loaded = store.load().expect("final config must be valid TOML");
        assert!(loaded.locale.starts_with("loc-"));
    }
}
