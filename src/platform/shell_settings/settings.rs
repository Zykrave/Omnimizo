//! Typed settings and presets for Start menu and File Explorer features backed by
//! per-user Windows settings.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::features::FeaturePreset;

/// Windows application theme mode stored in `AppsUseLightTheme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppTheme {
    /// Dark application mode.
    Dark,
    /// Light application mode.
    Light,
}

impl AppTheme {
    /// Value written to the `AppsUseLightTheme` registry value.
    pub const fn registry_value(self) -> u32 {
        match self {
            Self::Dark => 0,
            Self::Light => 1,
        }
    }
}

/// File Explorer item density stored in `UseCompactMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExplorerDensity {
    /// Denser compact view.
    Compact,
    /// Default comfortable view.
    Comfortable,
}

impl ExplorerDensity {
    /// Value written to the `UseCompactMode` registry value.
    pub const fn registry_value(self) -> u32 {
        match self {
            Self::Compact => 1,
            Self::Comfortable => 0,
        }
    }
}

/// Settings for Windows transparency effects (including the Start menu background).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StartTransparencySettings {
    /// Whether Windows transparency effects are enabled.
    pub transparency: bool,
}

impl Default for StartTransparencySettings {
    fn default() -> Self {
        Self { transparency: true }
    }
}

impl StartTransparencySettings {
    /// Parse and validate settings from stored JSON.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid Start transparency settings: {error}"))
    }

    /// Canonical settings JSON.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Settings for the application theme used by native Explorer context menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContextMenuThemeSettings {
    /// Application theme mode.
    pub theme: AppTheme,
}

impl Default for ContextMenuThemeSettings {
    fn default() -> Self {
        Self {
            theme: AppTheme::Dark,
        }
    }
}

impl ContextMenuThemeSettings {
    /// Parse and validate settings from stored JSON.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid context menu theme settings: {error}"))
    }

    /// Canonical settings JSON.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Settings for File Explorer item spacing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ExplorerSpacingSettings {
    /// Item density.
    pub density: ExplorerDensity,
}

impl Default for ExplorerSpacingSettings {
    fn default() -> Self {
        Self {
            density: ExplorerDensity::Comfortable,
        }
    }
}

impl ExplorerSpacingSettings {
    /// Parse and validate settings from stored JSON.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid Explorer spacing settings: {error}"))
    }

    /// Canonical settings JSON.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Named presets for Start menu transparency.
pub fn start_transparency_presets() -> Vec<FeaturePreset> {
    vec![
        FeaturePreset::new(
            "translucent",
            "Translucent",
            "Turn Windows transparency effects on so the native Start menu background is translucent.",
            StartTransparencySettings { transparency: true }.to_value(),
        ),
        FeaturePreset::new(
            "opaque",
            "Opaque",
            "Turn Windows transparency effects off for a solid native Start menu background.",
            StartTransparencySettings {
                transparency: false,
            }
            .to_value(),
        ),
    ]
}

/// Named presets for the Explorer context menu theme.
pub fn context_menu_theme_presets() -> Vec<FeaturePreset> {
    vec![
        FeaturePreset::new(
            "dark",
            "Dark",
            "Switch Windows to dark app mode for dark native context menus.",
            ContextMenuThemeSettings {
                theme: AppTheme::Dark,
            }
            .to_value(),
        ),
        FeaturePreset::new(
            "light",
            "Light",
            "Switch Windows to light app mode for light native context menus.",
            ContextMenuThemeSettings {
                theme: AppTheme::Light,
            }
            .to_value(),
        ),
    ]
}

/// Named presets for File Explorer spacing.
pub fn explorer_spacing_presets() -> Vec<FeaturePreset> {
    vec![
        FeaturePreset::new(
            "comfortable",
            "Comfortable",
            "Use the default File Explorer item spacing.",
            ExplorerSpacingSettings {
                density: ExplorerDensity::Comfortable,
            }
            .to_value(),
        ),
        FeaturePreset::new(
            "compact",
            "Compact",
            "Use File Explorer's compact view for denser items.",
            ExplorerSpacingSettings {
                density: ExplorerDensity::Compact,
            }
            .to_value(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_serialize_to_canonical_settings() {
        assert_eq!(
            StartTransparencySettings::default().to_value(),
            json!({ "transparency": true })
        );
        assert_eq!(
            ContextMenuThemeSettings::default().to_value(),
            json!({ "theme": "dark" })
        );
        assert_eq!(
            ExplorerSpacingSettings::default().to_value(),
            json!({ "density": "comfortable" })
        );
    }

    #[test]
    fn settings_reject_unknown_fields_and_invalid_values() {
        assert!(StartTransparencySettings::from_value(&json!({ "transparency": "yes" })).is_err());
        assert!(StartTransparencySettings::from_value(&json!({ "opacity": 0.5 })).is_err());
        assert!(ContextMenuThemeSettings::from_value(&json!({ "theme": "blue" })).is_err());
        assert!(ContextMenuThemeSettings::from_value(&json!({ "theme": "dark", "x": 1 })).is_err());
        assert!(ExplorerSpacingSettings::from_value(&json!({ "density": "tiny" })).is_err());
        assert!(ExplorerSpacingSettings::from_value(&json!({ "compact": true })).is_err());
    }

    #[test]
    fn values_map_to_native_registry_data() {
        assert_eq!(AppTheme::Dark.registry_value(), 0);
        assert_eq!(AppTheme::Light.registry_value(), 1);
        assert_eq!(ExplorerDensity::Compact.registry_value(), 1);
        assert_eq!(ExplorerDensity::Comfortable.registry_value(), 0);
    }

    #[test]
    fn presets_cover_each_choice() {
        assert_eq!(start_transparency_presets().len(), 2);
        assert_eq!(context_menu_theme_presets().len(), 2);
        assert_eq!(explorer_spacing_presets().len(), 2);
        for preset in context_menu_theme_presets() {
            assert!(ContextMenuThemeSettings::from_value(&preset.settings).is_ok());
        }
        for preset in explorer_spacing_presets() {
            assert!(ExplorerSpacingSettings::from_value(&preset.settings).is_ok());
        }
    }
}
