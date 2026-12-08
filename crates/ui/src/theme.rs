use app_core::ThemePreference;
use gpui::{App, Global, Hsla, WindowAppearance, rgb};

/// Semantic color palette for the pure-GPUI interface.
#[derive(Debug, Clone, Copy)]
pub struct ThemeColors {
    pub background: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub border: Hsla,
    pub foreground: Hsla,
    pub muted_foreground: Hsla,
    pub accent: Hsla,
    pub accent_foreground: Hsla,
    pub danger: Hsla,
}

impl ThemeColors {
    /// Default light color palette.
    #[must_use]
    pub fn light() -> Self {
        Self {
            background: rgb(0x00FA_FAFA).into(),
            surface: rgb(0x00FF_FFFF).into(),
            surface_hover: rgb(0x00F4_F4F5).into(),
            border: rgb(0x00E4_E4E7).into(),
            foreground: rgb(0x0018_181B).into(),
            muted_foreground: rgb(0x0071_717A).into(),
            accent: rgb(0x0025_63EB).into(),
            accent_foreground: rgb(0x00FF_FFFF).into(),
            danger: rgb(0x00DC_2626).into(),
        }
    }

    /// Default dark color palette.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            background: rgb(0x0009_090B).into(),
            surface: rgb(0x0018_181B).into(),
            surface_hover: rgb(0x0027_272A).into(),
            border: rgb(0x0027_272A).into(),
            foreground: rgb(0x00FA_FAFA).into(),
            muted_foreground: rgb(0x00A1_A1AA).into(),
            accent: rgb(0x003B_82F6).into(),
            accent_foreground: rgb(0x00FF_FFFF).into(),
            danger: rgb(0x00EF_4444).into(),
        }
    }
}

/// Global GPUI theme state.
#[derive(Debug, Clone, Copy)]
pub struct AppTheme {
    pub colors: ThemeColors,
}

impl Global for AppTheme {}

/// Returns the active theme colors from GPUI global state.
#[must_use]
pub fn theme(cx: &App) -> ThemeColors {
    cx.try_global::<AppTheme>()
        .map_or_else(ThemeColors::dark, |t| t.colors)
}

/// Applies the user's [`ThemePreference`] to the global GPUI theme.
pub fn apply_theme(pref: ThemePreference, cx: &mut App) {
    let colors = match pref {
        ThemePreference::Light => ThemeColors::light(),
        ThemePreference::Dark => ThemeColors::dark(),
        ThemePreference::System => match cx.window_appearance() {
            WindowAppearance::Light | WindowAppearance::VibrantLight => ThemeColors::light(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeColors::dark(),
        },
    };
    cx.set_global(AppTheme { colors });
}

/// Cycles between Light and Dark theme preferences.
#[must_use]
pub fn next_theme_preference(current: ThemePreference) -> ThemePreference {
    match current {
        ThemePreference::Light => ThemePreference::Dark,
        ThemePreference::Dark | ThemePreference::System => ThemePreference::Light,
    }
}
