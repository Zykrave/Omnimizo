//! Typed appearance settings, presets, and pure style resolution for the taskbar engine.
//!
//! Everything in this module is platform independent so validation and precedence rules can be
//! unit-tested on every build target. Win32 calls live in the sibling `windows` module.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::features::FeaturePreset;

/// Largest logical pixel inset or corner radius accepted for floating taskbars.
pub const MAX_LOGICAL_INSET: u32 = 48;

/// Native taskbar background rendering technique.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundMode {
    /// Transparent tinted gradient.
    Clear,
    /// Blurred translucent backdrop.
    Blur,
    /// Acrylic backdrop.
    Acrylic,
    /// Opaque solid colour.
    Solid,
}

impl BackgroundMode {
    /// Every background mode in display order.
    pub const ALL: [Self; 4] = [Self::Clear, Self::Blur, Self::Acrylic, Self::Solid];

    /// Display label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Blur => "Blur",
            Self::Acrylic => "Acrylic",
            Self::Solid => "Solid",
        }
    }
}

/// Configuration for the taskbar background feature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BackgroundStyle {
    /// Rendering mode.
    pub mode: BackgroundMode,
    /// Tint colour as sRGB bytes.
    pub color: [u8; 3],
    /// Tint opacity from 0.0 (fully transparent) to 1.0 (fully opaque).
    pub opacity: f64,
}

impl Default for BackgroundStyle {
    fn default() -> Self {
        Self::clear()
    }
}

impl BackgroundStyle {
    /// Fully transparent clear style.
    pub fn clear() -> Self {
        Self {
            mode: BackgroundMode::Clear,
            color: [0, 0, 0],
            opacity: 0.0,
        }
    }

    /// Validate ranges. Colour bytes are always valid by construction.
    pub fn validate(&self) -> Result<(), String> {
        if !self.opacity.is_finite() || !(0.0..=1.0).contains(&self.opacity) {
            return Err(format!(
                "opacity must be between 0.0 and 1.0 (got {})",
                self.opacity
            ));
        }
        Ok(())
    }

    /// Validate and round opacity to a stable three-decimal representation.
    pub fn normalized(&self) -> Result<Self, String> {
        self.validate()?;
        let opacity = ((self.opacity * 1000.0).round() / 1000.0).clamp(0.0, 1.0);
        Ok(Self {
            mode: self.mode,
            color: self.color,
            opacity,
        })
    }

    /// Parse and normalize settings JSON.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let parsed: Self = serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid taskbar appearance settings: {error}"))?;
        parsed.normalized()
    }

    /// Canonical settings JSON.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Accent state understood by the Windows shell accent policy.
    ///
    /// Mirrors the long-standing TranslucentTB mapping: 1 solid gradient, 2 transparent
    /// gradient, 3 blur behind, 4 acrylic blur behind.
    pub fn accent_state(&self) -> i32 {
        match self.mode {
            BackgroundMode::Clear => 2,
            BackgroundMode::Blur => 3,
            BackgroundMode::Acrylic => 4,
            BackgroundMode::Solid => 1,
        }
    }

    /// Accent gradient colour in Windows `0xAABBGGRR` byte order.
    ///
    /// Acrylic requires a non-zero alpha byte on Windows 10/11 (`0x00` breaks the compositor
    /// blur effect), so acrylic alpha is clamped to at least `1`.
    pub fn gradient_color(&self) -> u32 {
        let mut alpha = (self.opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
        if self.mode == BackgroundMode::Acrylic && alpha == 0 {
            alpha = 1;
        }
        (alpha << 24)
            | u32::from(self.color[0])
            | (u32::from(self.color[1]) << 8)
            | (u32::from(self.color[2]) << 16)
    }
}

/// Default background settings.
pub fn default_background() -> BackgroundStyle {
    BackgroundStyle::default()
}

/// Floating taskbar inset and rounded corner settings in logical pixels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FloatingStyle {
    /// Logical pixel gap between the taskbar visuals and screen edges.
    pub margin: u32,
    /// Logical pixel corner radius.
    pub corner_radius: u32,
}

impl Default for FloatingStyle {
    fn default() -> Self {
        Self {
            margin: 6,
            corner_radius: 12,
        }
    }
}

impl FloatingStyle {
    /// Validate logical ranges.
    pub fn validate(&self) -> Result<(), String> {
        if self.margin > MAX_LOGICAL_INSET {
            return Err(format!(
                "margin must be between 0 and {MAX_LOGICAL_INSET} logical pixels"
            ));
        }
        if self.corner_radius > MAX_LOGICAL_INSET {
            return Err(format!(
                "corner_radius must be between 0 and {MAX_LOGICAL_INSET} logical pixels"
            ));
        }
        Ok(())
    }

    /// Validate and return the canonical clone.
    pub fn normalized(&self) -> Result<Self, String> {
        self.validate()?;
        Ok(self.clone())
    }

    /// Parse and normalize settings JSON.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let parsed: Self = serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid floating taskbar settings: {error}"))?;
        parsed.normalized()
    }

    /// Canonical settings JSON.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Default floating taskbar settings.
pub fn default_floating() -> FloatingStyle {
    FloatingStyle::default()
}

/// Per-monitor appearance overrides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MonitorOverrides {
    /// Appearance applied to every secondary taskbar without a named override.
    pub secondary: Option<BackgroundStyle>,
    /// Appearance keyed by monitor device name, for example `\\.\DISPLAY2`.
    pub monitors: BTreeMap<String, BackgroundStyle>,
}

impl MonitorOverrides {
    /// Validate that at least one override exists and every entry is well-formed.
    pub fn validate(&self) -> Result<(), String> {
        if self.secondary.is_none() && self.monitors.is_empty() {
            return Err(
                "configure a secondary appearance or at least one named monitor override".into(),
            );
        }
        if let Some(style) = &self.secondary {
            style.validate()?;
        }
        for (name, style) in &self.monitors {
            validate_monitor_name(name)?;
            style
                .validate()
                .map_err(|error| format!("monitor '{name}': {error}"))?;
        }
        Ok(())
    }

    /// Validate and normalize all contained styles.
    pub fn normalized(&self) -> Result<Self, String> {
        self.validate()?;
        let secondary = match &self.secondary {
            Some(style) => Some(style.normalized()?),
            None => None,
        };
        let mut monitors = BTreeMap::new();
        for (name, style) in &self.monitors {
            let style = style
                .normalized()
                .map_err(|error| format!("monitor '{name}': {error}"))?;
            monitors.insert(name.clone(), style);
        }
        Ok(Self {
            secondary,
            monitors,
        })
    }

    /// Parse and normalize settings JSON.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let parsed: Self = serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid per-monitor settings: {error}"))?;
        parsed.normalized()
    }

    /// Canonical settings JSON.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

fn validate_monitor_name(name: &str) -> Result<(), String> {
    let valid = name.len() <= 64
        && name.strip_prefix("\\\\.\\").is_some_and(|rest| {
            !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_graphic())
        });
    if !valid {
        return Err(format!(
            "monitor key '{name}' must be a device name such as \\\\.\\DISPLAY2"
        ));
    }
    Ok(())
}

/// Default per-monitor overrides: secondary taskbars become clear and primary keeps its own
/// appearance.
pub fn default_monitor_overrides() -> MonitorOverrides {
    MonitorOverrides {
        secondary: Some(BackgroundStyle::clear()),
        monitors: BTreeMap::new(),
    }
}

/// Appearance overrides driven by maximized foreground windows and the Start menu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DynamicStyle {
    /// Style used while the foreground window is maximized.
    #[serde(default)]
    pub maximized: Option<BackgroundStyle>,
    /// Style used while the Start menu is open.
    #[serde(default)]
    pub start_open: Option<BackgroundStyle>,
}

impl Default for DynamicStyle {
    fn default() -> Self {
        Self {
            maximized: Some(BackgroundStyle {
                mode: BackgroundMode::Solid,
                color: [20, 20, 28],
                opacity: 0.85,
            }),
            start_open: Some(BackgroundStyle::clear()),
        }
    }
}

impl DynamicStyle {
    /// Validate that at least one condition has a style and all styles are in range.
    pub fn validate(&self) -> Result<(), String> {
        if self.maximized.is_none() && self.start_open.is_none() {
            return Err("configure a maximized style, a Start-open style, or both".into());
        }
        if let Some(style) = &self.maximized {
            style
                .validate()
                .map_err(|error| format!("maximized: {error}"))?;
        }
        if let Some(style) = &self.start_open {
            style
                .validate()
                .map_err(|error| format!("start_open: {error}"))?;
        }
        Ok(())
    }

    /// Validate and normalize all contained styles.
    pub fn normalized(&self) -> Result<Self, String> {
        self.validate()?;
        let maximized = match &self.maximized {
            Some(style) => Some(
                style
                    .normalized()
                    .map_err(|error| format!("maximized: {error}"))?,
            ),
            None => None,
        };
        let start_open = match &self.start_open {
            Some(style) => Some(
                style
                    .normalized()
                    .map_err(|error| format!("start_open: {error}"))?,
            ),
            None => None,
        };
        Ok(Self {
            maximized,
            start_open,
        })
    }

    /// Parse and normalize settings JSON.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let parsed: Self = serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid dynamic appearance settings: {error}"))?;
        parsed.normalized()
    }

    /// Canonical settings JSON.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Default dynamic appearance settings.
pub fn default_dynamic() -> DynamicStyle {
    DynamicStyle::default()
}

/// Observed conditions that drive dynamic appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DynamicConditions {
    /// The native Start menu is open.
    pub start_open: bool,
    /// The foreground window is maximized.
    pub maximized: bool,
}

/// Resolve the effective background for one taskbar window.
///
/// Precedence, from highest to lowest:
/// 1. a named per-monitor override matching the monitor device name;
/// 2. the secondary override on non-primary taskbars;
/// 3. a dynamic style for an active condition (`start_open` before `maximized`);
/// 4. the base taskbar background.
///
/// `None` means the taskbar accents should be restored to their default state.
pub fn resolve_background(
    base: Option<&BackgroundStyle>,
    overrides: Option<&MonitorOverrides>,
    dynamic: Option<&DynamicStyle>,
    conditions: &DynamicConditions,
    device: &str,
    primary: bool,
) -> Option<BackgroundStyle> {
    if let Some(overrides) = overrides {
        if let Some(style) = overrides.monitors.get(device) {
            return Some(style.clone());
        }
        if !primary && let Some(style) = &overrides.secondary {
            return Some(style.clone());
        }
    }
    if let Some(dynamic) = dynamic {
        if conditions.start_open
            && let Some(style) = &dynamic.start_open
        {
            return Some(style.clone());
        }
        if conditions.maximized
            && let Some(style) = &dynamic.maximized
        {
            return Some(style.clone());
        }
    }
    base.cloned()
}

/// Physical rounded-region geometry for one taskbar window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundedRegion {
    /// Left edge in window-local pixels.
    pub left: i32,
    /// Top edge in window-local pixels.
    pub top: i32,
    /// Right edge in window-local pixels.
    pub right: i32,
    /// Bottom edge in window-local pixels.
    pub bottom: i32,
    /// Width of the ellipse used to round corners.
    pub ellipse_width: i32,
    /// Height of the ellipse used to round corners.
    pub ellipse_height: i32,
}

/// Compute the inset rounded region for a taskbar window at its current DPI.
///
/// Returns `None` when the window is too small to hold a visible inset region.
pub fn rounded_region(
    width: i32,
    height: i32,
    dpi: u32,
    style: &FloatingStyle,
) -> Option<RoundedRegion> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let scale = if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 };
    let max_inset = (width.min(height) / 2 - 1).max(0);
    let inset = (f64::from(style.margin) * scale)
        .round()
        .clamp(0.0, f64::from(max_inset)) as i32;
    let left = inset;
    let top = inset;
    let right = width - inset;
    let bottom = height - inset;
    if right - left < 2 || bottom - top < 2 {
        return None;
    }
    let max_radius = (right - left).min(bottom - top) / 2;
    let radius = (f64::from(style.corner_radius) * scale)
        .round()
        .clamp(0.0, f64::from(max_radius)) as i32;
    let ellipse = (radius * 2).max(1);
    Some(RoundedRegion {
        left,
        top,
        right,
        bottom,
        ellipse_width: ellipse,
        ellipse_height: ellipse,
    })
}

/// Named background presets.
pub fn background_presets() -> Vec<FeaturePreset> {
    vec![
        FeaturePreset::new(
            "clear",
            "Clear",
            "Fully transparent taskbar tint.",
            BackgroundStyle::clear().to_value(),
        ),
        FeaturePreset::new(
            "blur",
            "Blur",
            "Blurred glass with a dark tint.",
            BackgroundStyle {
                mode: BackgroundMode::Blur,
                color: [20, 20, 28],
                opacity: 0.65,
            }
            .to_value(),
        ),
        FeaturePreset::new(
            "acrylic",
            "Acrylic",
            "Frosted acrylic with a dark tint.",
            BackgroundStyle {
                mode: BackgroundMode::Acrylic,
                color: [24, 24, 32],
                opacity: 0.35,
            }
            .to_value(),
        ),
        FeaturePreset::new(
            "solid",
            "Solid",
            "Opaque custom colour.",
            BackgroundStyle {
                mode: BackgroundMode::Solid,
                color: [26, 26, 34],
                opacity: 1.0,
            }
            .to_value(),
        ),
    ]
}

/// Named floating taskbar presets.
pub fn floating_presets() -> Vec<FeaturePreset> {
    vec![
        FeaturePreset::new(
            "compact",
            "Compact",
            "A small gap with softly rounded corners.",
            FloatingStyle {
                margin: 4,
                corner_radius: 8,
            }
            .to_value(),
        ),
        FeaturePreset::new(
            "floating",
            "Floating",
            "Balanced inset and rounded corners.",
            FloatingStyle::default().to_value(),
        ),
        FeaturePreset::new(
            "pill",
            "Pill",
            "A wider gap with pill-shaped ends.",
            FloatingStyle {
                margin: 8,
                corner_radius: 24,
            }
            .to_value(),
        ),
    ]
}

/// Named per-monitor presets applied to secondary taskbars.
pub fn monitor_presets() -> Vec<FeaturePreset> {
    vec![
        FeaturePreset::new(
            "clear-secondary",
            "Clear secondary",
            "Secondary taskbars become clear while the primary taskbar is unchanged.",
            default_monitor_overrides().to_value(),
        ),
        FeaturePreset::new(
            "blur-secondary",
            "Blur secondary",
            "Secondary taskbars use a blurred dark tint.",
            MonitorOverrides {
                secondary: Some(BackgroundStyle {
                    mode: BackgroundMode::Blur,
                    color: [20, 20, 28],
                    opacity: 0.65,
                }),
                monitors: BTreeMap::new(),
            }
            .to_value(),
        ),
        FeaturePreset::new(
            "solid-secondary",
            "Solid secondary",
            "Secondary taskbars use an opaque dark colour.",
            MonitorOverrides {
                secondary: Some(BackgroundStyle {
                    mode: BackgroundMode::Solid,
                    color: [26, 26, 34],
                    opacity: 1.0,
                }),
                monitors: BTreeMap::new(),
            }
            .to_value(),
        ),
    ]
}

/// Named dynamic appearance presets.
pub fn dynamic_presets() -> Vec<FeaturePreset> {
    vec![
        FeaturePreset::new(
            "default",
            "Maximized and Start",
            "Solid while a window is maximized and clear while Start is open.",
            DynamicStyle::default().to_value(),
        ),
        FeaturePreset::new(
            "solid-maximized",
            "Solid on maximize",
            "Use an opaque dark tint only while a window is maximized.",
            DynamicStyle {
                maximized: Some(BackgroundStyle {
                    mode: BackgroundMode::Solid,
                    color: [20, 20, 28],
                    opacity: 0.85,
                }),
                start_open: None,
            }
            .to_value(),
        ),
        FeaturePreset::new(
            "clear-start",
            "Clear on Start",
            "Clear the taskbar only while the Start menu is open.",
            DynamicStyle {
                maximized: None,
                start_open: Some(BackgroundStyle::clear()),
            }
            .to_value(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeSet;

    fn style(mode: BackgroundMode, color: [u8; 3], opacity: f64) -> BackgroundStyle {
        BackgroundStyle {
            mode,
            color,
            opacity,
        }
    }

    #[test]
    fn background_defaults_and_round_trip() {
        let parsed = BackgroundStyle::from_value(&json!({})).expect("empty object uses defaults");
        assert_eq!(parsed, BackgroundStyle::default());
        let custom = style(BackgroundMode::Blur, [1, 2, 3], 0.4567);
        let normalized = BackgroundStyle::from_value(&custom.to_value()).expect("round trip");
        assert_eq!(normalized.opacity, 0.457);
        assert_eq!(normalized.mode, BackgroundMode::Blur);
    }

    #[test]
    fn background_validation_rejects_bad_values() {
        assert!(BackgroundStyle::from_value(&json!({ "mode": "neon" })).is_err());
        assert!(BackgroundStyle::from_value(&json!({ "opacity": 1.5 })).is_err());
        assert!(BackgroundStyle::from_value(&json!({ "opacity": -0.1 })).is_err());
        assert!(BackgroundStyle::from_value(&json!({ "unknown": true })).is_err());
    }

    #[test]
    fn accent_mapping_and_gradient_encoding() {
        assert_eq!(
            style(BackgroundMode::Clear, [0, 0, 0], 0.0).accent_state(),
            2
        );
        assert_eq!(
            style(BackgroundMode::Blur, [0, 0, 0], 0.5).accent_state(),
            3
        );
        assert_eq!(
            style(BackgroundMode::Acrylic, [0, 0, 0], 0.8).accent_state(),
            4
        );
        assert_eq!(
            style(BackgroundMode::Solid, [0, 0, 0], 1.0).accent_state(),
            1
        );

        let color = style(BackgroundMode::Solid, [0x11, 0x22, 0x33], 1.0).gradient_color();
        assert_eq!(color, 0xFF33_2211);
        let half = style(BackgroundMode::Blur, [0x11, 0x22, 0x33], 0.5).gradient_color();
        assert_eq!(half >> 24, 128);
    }

    #[test]
    fn floating_validation_and_region_scaling() {
        assert!(FloatingStyle::from_value(&json!({ "margin": 49 })).is_err());
        assert!(FloatingStyle::from_value(&json!({ "corner_radius": 500 })).is_err());
        assert!(FloatingStyle::from_value(&json!({ "margin": 6 })).is_ok());

        let region = rounded_region(1920, 48, 96, &FloatingStyle::default()).expect("region");
        assert_eq!(
            region,
            RoundedRegion {
                left: 6,
                top: 6,
                right: 1914,
                bottom: 42,
                ellipse_width: 24,
                ellipse_height: 24,
            }
        );

        let scaled = rounded_region(2880, 72, 144, &FloatingStyle::default()).expect("scaled");
        assert_eq!(scaled.left, 9);
        assert_eq!(scaled.top, 9);
        assert_eq!(scaled.right, 2871);
        assert_eq!(scaled.bottom, 63);
        assert_eq!(scaled.ellipse_width, 36);
        assert_eq!(scaled.ellipse_height, 36);

        let tiny = rounded_region(
            20,
            10,
            96,
            &FloatingStyle {
                margin: 48,
                corner_radius: 48,
            },
        )
        .expect("clamped");
        assert_eq!(tiny.left, 4);
        assert_eq!(tiny.right, 16);
        assert_eq!(tiny.bottom, 6);
        assert_eq!(tiny.ellipse_width, 2);

        assert!(rounded_region(0, 48, 96, &FloatingStyle::default()).is_none());
        assert!(rounded_region(1, 1, 96, &FloatingStyle::default()).is_none());
    }

    #[test]
    fn monitor_overrides_validation() {
        let defaults = default_monitor_overrides();
        assert!(defaults.validate().is_ok());
        assert_eq!(
            MonitorOverrides::from_value(&defaults.to_value()).expect("round trip"),
            defaults
        );
        assert!(MonitorOverrides::from_value(&json!({})).is_err());

        let named = MonitorOverrides {
            secondary: None,
            monitors: BTreeMap::from([(r"\\.\DISPLAY2".to_string(), BackgroundStyle::clear())]),
        };
        assert!(named.validate().is_ok());
        assert!(MonitorOverrides::from_value(&named.to_value()).is_ok());

        let bad_name = MonitorOverrides {
            secondary: Some(BackgroundStyle::clear()),
            monitors: BTreeMap::from([("DISPLAY2".to_string(), BackgroundStyle::clear())]),
        };
        assert!(bad_name.validate().is_err());
    }

    #[test]
    fn dynamic_style_validation() {
        let defaults = default_dynamic();
        assert!(defaults.validate().is_ok());
        assert_eq!(
            DynamicStyle::from_value(&defaults.to_value()).expect("round trip"),
            defaults
        );
        assert!(DynamicStyle::from_value(&json!({})).is_err());
        assert!(
            DynamicStyle::from_value(&json!({ "maximized": null, "start_open": null })).is_err()
        );
        assert!(DynamicStyle::from_value(&json!({ "maximized": { "opacity": 2.0 } })).is_err());
    }

    #[test]
    fn resolution_precedence_is_explicit() {
        let base = style(BackgroundMode::Acrylic, [10, 10, 10], 0.8);
        let named = style(BackgroundMode::Solid, [20, 20, 20], 1.0);
        let secondary = style(BackgroundMode::Blur, [30, 30, 30], 0.6);
        let start = style(BackgroundMode::Clear, [0, 0, 0], 0.0);
        let maximized = style(BackgroundMode::Solid, [40, 40, 40], 0.9);
        let overrides = MonitorOverrides {
            secondary: Some(secondary.clone()),
            monitors: BTreeMap::from([(r"\\.\DISPLAY2".to_string(), named.clone())]),
        };
        let dynamic = DynamicStyle {
            maximized: Some(maximized.clone()),
            start_open: Some(start.clone()),
        };
        let none = DynamicConditions::default();
        let start_conditions = DynamicConditions {
            start_open: true,
            maximized: true,
        };
        let maximized_conditions = DynamicConditions {
            start_open: false,
            maximized: true,
        };

        assert_eq!(
            resolve_background(
                Some(&base),
                Some(&overrides),
                Some(&dynamic),
                &start_conditions,
                r"\\.\DISPLAY1",
                true,
            ),
            Some(start)
        );
        assert_eq!(
            resolve_background(
                Some(&base),
                Some(&overrides),
                Some(&dynamic),
                &maximized_conditions,
                r"\\.\DISPLAY1",
                true,
            ),
            Some(maximized)
        );
        assert_eq!(
            resolve_background(
                Some(&base),
                Some(&overrides),
                Some(&dynamic),
                &none,
                r"\\.\DISPLAY1",
                true,
            ),
            Some(base.clone())
        );
        assert_eq!(
            resolve_background(
                Some(&base),
                Some(&overrides),
                Some(&dynamic),
                &start_conditions,
                r"\\.\DISPLAY2",
                false,
            ),
            Some(named)
        );
        assert_eq!(
            resolve_background(
                Some(&base),
                Some(&overrides),
                Some(&dynamic),
                &start_conditions,
                r"\\.\DISPLAY3",
                false,
            ),
            Some(secondary)
        );
        assert_eq!(
            resolve_background(None, None, None, &none, r"\\.\DISPLAY1", true),
            None
        );
    }

    #[test]
    fn presets_are_unique_and_valid() {
        let groups: [(&str, Vec<FeaturePreset>); 4] = [
            ("background", background_presets()),
            ("floating", floating_presets()),
            ("monitor", monitor_presets()),
            ("dynamic", dynamic_presets()),
        ];
        let mut ids = BTreeSet::new();
        let mut background_count = 0;
        for (group, presets) in groups {
            assert!(!presets.is_empty(), "{group} presets missing");
            for preset in presets {
                assert!(
                    ids.insert((group, preset.id.clone())),
                    "duplicate {group} preset {}",
                    preset.id
                );
                assert!(!preset.label.trim().is_empty());
                assert!(!preset.description.trim().is_empty());
                match group {
                    "background" => {
                        assert!(BackgroundStyle::from_value(&preset.settings).is_ok());
                        background_count += 1;
                    }
                    "floating" => {
                        assert!(FloatingStyle::from_value(&preset.settings).is_ok());
                    }
                    "monitor" => {
                        assert!(MonitorOverrides::from_value(&preset.settings).is_ok());
                    }
                    _ => assert!(DynamicStyle::from_value(&preset.settings).is_ok()),
                }
            }
        }
        assert_eq!(background_count, 4);
    }

    #[test]
    fn default_background_is_clear_and_acrylic_clamps_zero_alpha() {
        let default_style = BackgroundStyle::default();
        assert_eq!(default_style.mode, BackgroundMode::Clear);
        assert_eq!(default_style.opacity, 0.0);

        let acrylic = BackgroundStyle {
            mode: BackgroundMode::Acrylic,
            color: [16, 32, 48],
            opacity: 0.0,
        };
        assert_eq!(acrylic.gradient_color() >> 24, 1);
    }
}
