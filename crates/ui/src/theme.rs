use gpui::{App, Global, Hsla, WindowAppearance, rgb};
use sektor_core::{BloatSafety, FileCategory, ThemePreference};

/// Semantic color palette for the pure-GPUI interface.
#[derive(Debug, Clone, Copy)]
pub struct ThemeColors {
    pub background: Hsla,
    pub surface: Hsla,
    pub surface_elevated: Hsla,
    pub surface_hover: Hsla,
    pub border: Hsla,
    pub foreground: Hsla,
    pub muted_foreground: Hsla,
    pub accent: Hsla,
    pub accent_foreground: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
}

impl ThemeColors {
    /// Polished zinc/slate light color palette.
    #[must_use]
    pub fn light() -> Self {
        Self {
            background: rgb(0x00F8_FAFC).into(),
            surface: rgb(0x00FF_FFFF).into(),
            surface_elevated: rgb(0x00F1_F5F9).into(),
            surface_hover: rgb(0x00E2_E8F0).into(),
            border: rgb(0x00E2_E8F0).into(),
            foreground: rgb(0x000F_172A).into(),
            muted_foreground: rgb(0x0064_748B).into(),
            accent: rgb(0x0025_63EB).into(),
            accent_foreground: rgb(0x00FF_FFFF).into(),
            success: rgb(0x0016_A34A).into(),
            warning: rgb(0x00D9_7706).into(),
            danger: rgb(0x00DC_2626).into(),
        }
    }

    /// Polished zinc/slate dark color palette.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            background: rgb(0x0009_090B).into(),
            surface: rgb(0x0012_1215).into(),
            surface_elevated: rgb(0x001C_1C21).into(),
            surface_hover: rgb(0x0027_272A).into(),
            border: rgb(0x0027_272A).into(),
            foreground: rgb(0x00FA_FAFA).into(),
            muted_foreground: rgb(0x00A1_A1AA).into(),
            accent: rgb(0x003B_82F6).into(),
            accent_foreground: rgb(0x00FF_FFFF).into(),
            success: rgb(0x0022_C55E).into(),
            warning: rgb(0x00F5_9E0B).into(),
            danger: rgb(0x00EF_4444).into(),
        }
    }

    /// Returns whether this palette represents a dark surface theme.
    #[must_use]
    pub fn is_dark(&self) -> bool {
        self.background.l < 0.5
    }

    /// Returns a distinct, high-contrast categorical color tuned for the active theme.
    #[must_use]
    pub fn category_color(&self, cat: FileCategory) -> Hsla {
        let (dark_hex, light_hex) = match cat {
            FileCategory::Code => (0x003B_82F6, 0x0025_63EB),
            FileCategory::Media => (0x00A8_55F7, 0x0093_33EA),
            FileCategory::Archives => (0x00EA_B308, 0x00CA_8A04),
            FileCategory::Apps => (0x0006_B6D4, 0x0008_91B2),
            FileCategory::Caches => (0x00F9_7316, 0x00EA_580C),
            FileCategory::AiData => (0x0010_B981, 0x0005_9669),
            FileCategory::System => (0x0064_748B, 0x0047_5569),
            FileCategory::Other => (0x0052_525B, 0x0071_717A),
        };
        rgb(if self.is_dark() { dark_hex } else { light_hex }).into()
    }

    /// Maps a bloat cleanup safety level to its semantic status color.
    #[must_use]
    pub fn safety_color(&self, safety: BloatSafety) -> Hsla {
        match safety {
            BloatSafety::Safe => self.success,
            BloatSafety::Caution => self.warning,
            BloatSafety::Review => self.accent,
        }
    }

    /// Applies depth and hover shading to a category color for Sunburst and Treemap charts.
    #[must_use]
    pub fn shade_chart(
        &self,
        cat: FileCategory,
        depth: u8,
        smaller: bool,
        hover: Option<bool>,
    ) -> Hsla {
        let dark = self.is_dark();
        let mut c = self.category_color(cat);
        if smaller {
            c.s *= 0.35;
            c.l = if dark { 0.33 } else { 0.67 };
        } else if depth > 1 {
            let step = f32::from(depth - 1);
            c.s = (c.s * (1.0 - step * 0.08)).clamp(0.12, 1.0);
            c.l = (c.l + step * 0.045).clamp(0.24, 0.80);
        }
        match hover {
            Some(true) => {
                c.s = (c.s + 0.09).min(1.0);
                c.l = (c.l + if dark { 0.09 } else { -0.06 }).clamp(0.22, 0.84);
                c.a = 1.0;
            }
            Some(false) => c.a *= 0.48,
            None => c.a = 0.94,
        }
        c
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
