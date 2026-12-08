use serde::{Deserialize, Serialize};

const MIN_WINDOW_WIDTH: f32 = 860.0;
const MIN_WINDOW_HEIGHT: f32 = 560.0;
const DEFAULT_WINDOW_WIDTH: f32 = 1280.0;
const DEFAULT_WINDOW_HEIGHT: f32 = 820.0;

/// User-selected application theme mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

/// Byte formatting base matching macOS Finder (decimal) or technical tools (binary).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizeUnit {
    #[default]
    Decimal,
    Binary,
}

/// Persisted window dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub width: f32,
    pub height: f32,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            width: DEFAULT_WINDOW_WIDTH,
            height: DEFAULT_WINDOW_HEIGHT,
        }
    }
}

impl WindowGeometry {
    /// Clamps window dimensions to safe minimum bounds.
    #[must_use]
    pub fn clamped(self) -> Self {
        let width = if self.width.is_finite() {
            self.width.max(MIN_WINDOW_WIDTH)
        } else {
            DEFAULT_WINDOW_WIDTH
        };
        let height = if self.height.is_finite() {
            self.height.max(MIN_WINDOW_HEIGHT)
        } else {
            DEFAULT_WINDOW_HEIGHT
        };
        Self { width, height }
    }
}

/// Top-level user configuration persisted to disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme: ThemePreference,
    pub size_unit: SizeUnit,
    pub locale: String,
    pub window: WindowGeometry,
    pub last_root: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemePreference::default(),
            size_unit: SizeUnit::default(),
            locale: "en".to_owned(),
            window: WindowGeometry::default(),
            last_root: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_window_bounds_clamped_to_minimum() {
        let clamped = WindowGeometry {
            width: 100.0,
            height: -5.0,
        }
        .clamped();
        assert!(clamped.width >= MIN_WINDOW_WIDTH);
        assert!(clamped.height >= MIN_WINDOW_HEIGHT);
    }

    #[test]
    fn test_app_config_default_values() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.theme, ThemePreference::System);
        assert_eq!(cfg.size_unit, SizeUnit::Decimal);
        assert_eq!(cfg.locale, "en");
    }
}
