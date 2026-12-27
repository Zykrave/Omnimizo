//! Interface theme engine: palettes, accent colours, and egui style application.
//!
//! Both the dark and light palettes are always installed so that switching the theme
//! preference takes effect immediately without restarting the application.

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Visuals};

use crate::config::{ThemeMode, UiConfig};

/// Default coral accent (`#F08070`).
pub const DEFAULT_ACCENT: [u8; 3] = [240, 128, 112];

/// A named accent colour offered in appearance settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccentPreset {
    /// Display name.
    pub name: &'static str,
    /// sRGB components.
    pub rgb: [u8; 3],
}

/// Accent presets shown in the appearance settings.
pub const ACCENT_PRESETS: [AccentPreset; 6] = [
    AccentPreset {
        name: "Coral",
        rgb: DEFAULT_ACCENT,
    },
    AccentPreset {
        name: "Sky",
        rgb: [0x5C, 0xA8, 0xF5],
    },
    AccentPreset {
        name: "Mint",
        rgb: [0x5F, 0xD3, 0xA2],
    },
    AccentPreset {
        name: "Violet",
        rgb: [0xA8, 0x8B, 0xF5],
    },
    AccentPreset {
        name: "Amber",
        rgb: [0xF2, 0xBE, 0x5C],
    },
    AccentPreset {
        name: "Rose",
        rgb: [0xF0, 0x7A, 0xA8],
    },
];

/// Resolve the persisted accent option to concrete sRGB components.
pub fn accent_rgb(accent: Option<[u8; 3]>) -> [u8; 3] {
    accent.unwrap_or(DEFAULT_ACCENT)
}

/// Convert a persisted theme mode to egui's theme preference.
pub fn theme_preference(mode: ThemeMode) -> egui::ThemePreference {
    match mode {
        ThemeMode::System => egui::ThemePreference::System,
        ThemeMode::Light => egui::ThemePreference::Light,
        ThemeMode::Dark => egui::ThemePreference::Dark,
    }
}

/// Resolved colour palette for one concrete theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Whether the dark palette is active.
    pub is_dark: bool,
    /// Main window background.
    pub bg: Color32,
    /// Sidebar background.
    pub sidebar: Color32,
    /// Card background.
    pub card: Color32,
    /// Elevated control background.
    pub elevated: Color32,
    /// Primary text.
    pub text: Color32,
    /// Secondary and helper text.
    pub secondary: Color32,
    /// Accent colour chosen by the user.
    pub accent: Color32,
    /// Foreground used on top of the accent colour.
    pub on_accent: Color32,
    /// Subtle borders and separators.
    pub border: Color32,
    /// Success and supported status.
    pub success: Color32,
    /// Experimental and warning status.
    pub warning: Color32,
    /// Error status.
    pub danger: Color32,
}

impl Palette {
    /// Build the palette for a concrete egui theme and accent colour.
    pub fn new(theme: impl Into<egui::ThemePreference>, accent: [u8; 3]) -> Self {
        let is_dark = !matches!(theme.into(), egui::ThemePreference::Light);
        let accent = Color32::from_rgb(accent[0], accent[1], accent[2]);
        let on_accent = Color32::from_rgb(23, 23, 28);

        if is_dark {
            Self {
                is_dark,
                bg: Color32::from_rgb(0x17, 0x17, 0x1C),
                sidebar: Color32::from_rgb(0x20, 0x20, 0x27),
                card: Color32::from_rgb(0x26, 0x26, 0x2F),
                elevated: Color32::from_rgb(0x30, 0x30, 0x3A),
                text: Color32::from_rgb(0xF1, 0xF0, 0xF4),
                secondary: Color32::from_rgb(0xA9, 0xA7, 0xB3),
                accent,
                on_accent,
                border: Color32::from_rgb(0x3C, 0x3B, 0x46),
                success: Color32::from_rgb(0x6E, 0xD2, 0x8C),
                warning: Color32::from_rgb(0xF0, 0xBE, 0x64),
                danger: Color32::from_rgb(0xF0, 0x78, 0x78),
            }
        } else {
            Self {
                is_dark,
                bg: Color32::from_rgb(0xF4, 0xF3, 0xF6),
                sidebar: Color32::from_rgb(0xEA, 0xE8, 0xEE),
                card: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                elevated: Color32::from_rgb(0xF7, 0xF6, 0xF9),
                text: Color32::from_rgb(0x1D, 0x1C, 0x22),
                secondary: Color32::from_rgb(0x66, 0x63, 0x70),
                accent,
                on_accent,
                border: Color32::from_rgb(0xD9, 0xD6, 0xE0),
                success: Color32::from_rgb(0x2F, 0x9B, 0x5A),
                warning: Color32::from_rgb(0xB9, 0x7A, 0x16),
                danger: Color32::from_rgb(0xC6, 0x42, 0x42),
            }
        }
    }

    /// Background fill for a rounded card.
    pub fn card_frame(self, margin: i8) -> egui::Frame {
        egui::Frame::new()
            .fill(self.card)
            .stroke(Stroke::new(1.0, self.border))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(margin))
    }

    /// Soft translucent accent tint used behind selected navigation and pills.
    pub fn accent_soft(self, alpha: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(self.accent.r(), self.accent.g(), self.accent.b(), alpha)
    }
}

/// Apply the user's appearance preferences to the egui context.
pub fn apply(ctx: &egui::Context, ui_config: &UiConfig) {
    let accent = accent_rgb(ui_config.accent);
    ctx.set_theme(theme_preference(ui_config.theme));

    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let palette = Palette::new(theme, accent);
        ctx.set_visuals_of(theme, visuals_for(palette));
        ctx.style_mut_of(theme, |style| {
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(12.0, 7.0);
            style.spacing.interact_size = egui::vec2(36.0, 30.0);
            style.spacing.window_margin = Margin::same(12);
            style.spacing.menu_margin = Margin::same(8);
        });
    }
}

fn visuals_for(palette: Palette) -> Visuals {
    let mut visuals = if palette.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.override_text_color = Some(palette.text);
    visuals.weak_text_color = Some(palette.secondary);
    visuals.hyperlink_color = palette.accent;
    visuals.panel_fill = palette.bg;
    visuals.window_fill = palette.card;
    visuals.window_stroke = Stroke::new(1.0, palette.border);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.faint_bg_color = palette.card;
    visuals.extreme_bg_color = palette.elevated;
    visuals.text_edit_bg_color = Some(palette.elevated);
    visuals.warn_fg_color = palette.warning;
    visuals.error_fg_color = palette.danger;

    visuals.selection.bg_fill = palette.accent_soft(90);
    visuals.selection.stroke = Stroke::new(1.0, palette.accent);

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = palette.bg;
    widgets.noninteractive.weak_bg_fill = palette.bg;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette.border);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, palette.text);
    widgets.noninteractive.corner_radius = CornerRadius::same(10);

    widgets.inactive.bg_fill = palette.elevated;
    widgets.inactive.weak_bg_fill = palette.elevated;
    widgets.inactive.bg_stroke = Stroke::new(1.0, palette.border);
    widgets.inactive.fg_stroke = Stroke::new(1.0, palette.text);
    widgets.inactive.corner_radius = CornerRadius::same(10);

    widgets.hovered.bg_fill = palette.elevated;
    widgets.hovered.weak_bg_fill = palette.card;
    widgets.hovered.bg_stroke = Stroke::new(1.0, palette.accent);
    widgets.hovered.fg_stroke = Stroke::new(1.0, palette.text);
    widgets.hovered.corner_radius = CornerRadius::same(10);

    widgets.active.bg_fill = palette.accent;
    widgets.active.weak_bg_fill = palette.accent;
    widgets.active.bg_stroke = Stroke::new(1.0, palette.accent);
    widgets.active.fg_stroke = Stroke::new(1.0, palette.on_accent);
    widgets.active.corner_radius = CornerRadius::same(10);

    widgets.open.bg_fill = palette.card;
    widgets.open.weak_bg_fill = palette.card;
    widgets.open.bg_stroke = Stroke::new(1.0, palette.border);
    widgets.open.fg_stroke = Stroke::new(1.0, palette.text);
    widgets.open.corner_radius = CornerRadius::same(10);

    visuals
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_accent_is_coral() {
        assert_eq!(accent_rgb(None), [240, 128, 112]);
        assert_eq!(accent_rgb(Some([1, 2, 3])), [1, 2, 3]);
    }

    #[test]
    fn theme_preferences_map_to_egui() {
        assert_eq!(
            theme_preference(ThemeMode::System),
            egui::ThemePreference::System
        );
        assert_eq!(
            theme_preference(ThemeMode::Light),
            egui::ThemePreference::Light
        );
        assert_eq!(
            theme_preference(ThemeMode::Dark),
            egui::ThemePreference::Dark
        );
    }

    #[test]
    fn dark_palette_matches_design_tokens() {
        let palette = Palette::new(egui::Theme::Dark, DEFAULT_ACCENT);
        assert!(palette.is_dark);
        assert_eq!(palette.bg, Color32::from_rgb(0x17, 0x17, 0x1C));
        assert_eq!(palette.sidebar, Color32::from_rgb(0x20, 0x20, 0x27));
        assert_eq!(palette.card, Color32::from_rgb(0x26, 0x26, 0x2F));
        assert_eq!(palette.text, Color32::from_rgb(0xF1, 0xF0, 0xF4));
        assert_eq!(palette.accent, Color32::from_rgb(240, 128, 112));
    }

    #[test]
    fn light_palette_uses_light_surfaces() {
        let palette = Palette::new(egui::ThemePreference::Light, [0x5C, 0xA8, 0xF5]);
        assert!(!palette.is_dark);
        assert_eq!(palette.bg, Color32::from_rgb(0xF4, 0xF3, 0xF6));
        assert_eq!(palette.card, Color32::from_rgb(255, 255, 255));
        assert_eq!(palette.accent, Color32::from_rgb(0x5C, 0xA8, 0xF5));
    }

    #[test]
    fn accent_presets_include_coral_first() {
        assert_eq!(ACCENT_PRESETS[0].rgb, DEFAULT_ACCENT);
        assert!(ACCENT_PRESETS.iter().all(|preset| !preset.name.is_empty()));
    }
}
