//! Typed settings and presets for native taskbar behavior features.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::features::FeaturePreset;

/// Alignment applied to the native taskbar buttons through `TaskbarAl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskbarAlignment {
    /// Buttons start at the left edge.
    Left,
    /// Buttons are centred (Windows 11 default).
    Center,
}

impl TaskbarAlignment {
    /// Value written to the Explorer `TaskbarAl` registry value.
    pub const fn registry_value(self) -> u32 {
        match self {
            Self::Left => 0,
            Self::Center => 1,
        }
    }
}

/// Native taskbar size preset applied through `TaskbarSi`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskbarSize {
    /// Small taskbar.
    Small,
    /// Medium taskbar (Windows 11 default).
    Medium,
    /// Large taskbar.
    Large,
}

impl TaskbarSize {
    /// Value written to the Explorer `TaskbarSi` registry value.
    pub const fn registry_value(self) -> u32 {
        match self {
            Self::Small => 0,
            Self::Medium => 1,
            Self::Large => 2,
        }
    }
}

/// Settings for the native taskbar auto-hide feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AutoHideSettings {
    /// Whether the taskbar hides automatically when windows do not touch the screen edge.
    pub auto_hide: bool,
}

impl Default for AutoHideSettings {
    fn default() -> Self {
        Self { auto_hide: true }
    }
}

impl AutoHideSettings {
    /// Parse and validate settings from stored JSON.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid auto-hide settings: {error}"))
    }

    /// Canonical settings JSON.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Settings for the native taskbar alignment feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AlignmentSettings {
    /// Button alignment.
    pub alignment: TaskbarAlignment,
}

impl Default for AlignmentSettings {
    fn default() -> Self {
        Self {
            alignment: TaskbarAlignment::Center,
        }
    }
}

impl AlignmentSettings {
    /// Parse and validate settings from stored JSON.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid taskbar alignment settings: {error}"))
    }

    /// Canonical settings JSON.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Settings for the native taskbar size feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SizeSettings {
    /// Size preset.
    pub size: TaskbarSize,
}

impl Default for SizeSettings {
    fn default() -> Self {
        Self {
            size: TaskbarSize::Medium,
        }
    }
}

impl SizeSettings {
    /// Parse and validate settings from stored JSON.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid taskbar size settings: {error}"))
    }

    /// Canonical settings JSON.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Named presets for the auto-hide feature.
pub fn auto_hide_presets() -> Vec<FeaturePreset> {
    vec![
        FeaturePreset::new(
            "auto-hide",
            "Auto-hide",
            "Hide the taskbar automatically when windows do not touch the screen edge.",
            AutoHideSettings { auto_hide: true }.to_value(),
        ),
        FeaturePreset::new(
            "always-visible",
            "Always visible",
            "Keep the native taskbar visible at all times.",
            AutoHideSettings { auto_hide: false }.to_value(),
        ),
    ]
}

/// Named presets for the alignment feature.
pub fn alignment_presets() -> Vec<FeaturePreset> {
    vec![
        FeaturePreset::new(
            "center",
            "Centre",
            "Centre the native taskbar buttons, the Windows 11 default.",
            AlignmentSettings {
                alignment: TaskbarAlignment::Center,
            }
            .to_value(),
        ),
        FeaturePreset::new(
            "left",
            "Left",
            "Align the native taskbar buttons to the left edge.",
            AlignmentSettings {
                alignment: TaskbarAlignment::Left,
            }
            .to_value(),
        ),
    ]
}

/// Named presets for the size feature.
pub fn size_presets() -> Vec<FeaturePreset> {
    vec![
        FeaturePreset::new(
            "small",
            "Small",
            "Use the compact native taskbar size.",
            SizeSettings {
                size: TaskbarSize::Small,
            }
            .to_value(),
        ),
        FeaturePreset::new(
            "medium",
            "Medium",
            "Use the default Windows 11 taskbar size.",
            SizeSettings {
                size: TaskbarSize::Medium,
            }
            .to_value(),
        ),
        FeaturePreset::new(
            "large",
            "Large",
            "Use the larger native taskbar size.",
            SizeSettings {
                size: TaskbarSize::Large,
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
            AutoHideSettings::default().to_value(),
            json!({ "auto_hide": true })
        );
        assert_eq!(
            AlignmentSettings::default().to_value(),
            json!({ "alignment": "center" })
        );
        assert_eq!(
            SizeSettings::default().to_value(),
            json!({ "size": "medium" })
        );
    }

    #[test]
    fn settings_reject_unknown_fields_and_invalid_values() {
        assert!(AutoHideSettings::from_value(&json!({ "auto_hide": "yes" })).is_err());
        assert!(AutoHideSettings::from_value(&json!({ "delay": 5 })).is_err());
        assert!(AlignmentSettings::from_value(&json!({ "alignment": "right" })).is_err());
        assert!(SizeSettings::from_value(&json!({ "size": "huge" })).is_err());
        assert!(SizeSettings::from_value(&json!({ "size": "large", "extra": 1 })).is_err());
    }

    #[test]
    fn values_map_to_native_registry_data() {
        assert_eq!(TaskbarAlignment::Left.registry_value(), 0);
        assert_eq!(TaskbarAlignment::Center.registry_value(), 1);
        assert_eq!(TaskbarSize::Small.registry_value(), 0);
        assert_eq!(TaskbarSize::Medium.registry_value(), 1);
        assert_eq!(TaskbarSize::Large.registry_value(), 2);
    }

    #[test]
    fn presets_cover_each_choice() {
        assert_eq!(auto_hide_presets().len(), 2);
        assert_eq!(alignment_presets().len(), 2);
        assert_eq!(size_presets().len(), 3);
        for preset in size_presets() {
            assert!(SizeSettings::from_value(&preset.settings).is_ok());
        }
    }
}
