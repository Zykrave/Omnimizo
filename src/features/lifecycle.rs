//! Feature metadata, states, errors, and the lifecycle trait implemented by backends.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::platform::CompatibilityReport;
use crate::platform::helper::HelperManager;
use crate::platform::shell_settings::ShellSettingsEngine;
use crate::platform::taskbar::TaskbarEngine;
use crate::platform::taskbar_behavior::TaskbarBehaviorEngine;
use crate::runtime::AppPaths;

/// Stable identifier for a feature, for example `taskbar.appearance`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FeatureId(String);

impl FeatureId {
    /// Maximum accepted length in bytes.
    pub const MAX_LEN: usize = 64;

    /// Validate and wrap a feature identifier.
    ///
    /// IDs contain only lowercase ASCII letters, digits, `.`, `_`, and `-`, and must start
    /// and end with a letter or digit.
    pub fn new(raw: impl Into<String>) -> Result<Self, FeatureError> {
        let raw = raw.into();
        let bytes = raw.as_bytes();
        let valid = !bytes.is_empty()
            && raw.len() <= Self::MAX_LEN
            && bytes.iter().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'_' | b'-')
            })
            && bytes
                .first()
                .is_some_and(|byte| byte.is_ascii_alphanumeric())
            && bytes
                .last()
                .is_some_and(|byte| byte.is_ascii_alphanumeric());

        if valid {
            Ok(Self(raw))
        } else {
            Err(FeatureError::InvalidId(raw))
        }
    }

    /// Borrow the identifier as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FeatureId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for FeatureId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Grouping used by the feature catalog and navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    /// Native taskbar background, colour, shape, and per-monitor appearance.
    TaskbarAppearance,
    /// Native taskbar sizing, alignment, interaction, and buttons.
    TaskbarBehavior,
    /// Native Start button and Start menu customization.
    StartMenu,
    /// Native File Explorer customization.
    FileExplorer,
    /// Notifications, Quick Settings, Control Center, clock, and volume UI.
    ShellNotifications,
}

impl Category {
    /// Every category in display order.
    pub const ALL: [Self; 5] = [
        Self::TaskbarAppearance,
        Self::TaskbarBehavior,
        Self::StartMenu,
        Self::FileExplorer,
        Self::ShellNotifications,
    ];

    /// Display label.
    pub fn label(self) -> &'static str {
        match self {
            Self::TaskbarAppearance => "Taskbar appearance",
            Self::TaskbarBehavior => "Taskbar behavior",
            Self::StartMenu => "Start menu",
            Self::FileExplorer => "File Explorer",
            Self::ShellNotifications => "Shell & notifications",
        }
    }

    /// Stable lowercase slug used for URLs, files, and widget IDs.
    pub fn slug(self) -> &'static str {
        match self {
            Self::TaskbarAppearance => "taskbar-appearance",
            Self::TaskbarBehavior => "taskbar-behavior",
            Self::StartMenu => "start-menu",
            Self::FileExplorer => "file-explorer",
            Self::ShellNotifications => "shell-notifications",
        }
    }

    /// Look up a category by its slug.
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.slug() == slug)
    }
}

/// How complete and safe a feature backend is on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    /// Backend exists and is considered stable.
    Supported,
    /// Backend exists but depends on shell behavior that may change between builds. The user
    /// must opt in explicitly.
    Experimental,
    /// No backend exists or the feature cannot be provided reliably. The reason is shown.
    Unsupported(String),
}

impl Availability {
    /// A feature that has no backend in this build.
    pub fn not_implemented() -> Self {
        Self::Unsupported("Not implemented in this build.".into())
    }

    /// Whether the user may try to enable the feature.
    pub fn is_available(&self) -> bool {
        !matches!(self, Self::Unsupported(_))
    }

    /// Short badge label for cards.
    pub fn badge_label(&self) -> &'static str {
        match self {
            Self::Supported => "Available",
            Self::Experimental => "Experimental",
            Self::Unsupported(_) => "Unavailable",
        }
    }

    /// Explanation for unsupported features.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Unsupported(reason) => Some(reason),
            Self::Supported | Self::Experimental => None,
        }
    }
}

/// What happens to Windows state when a feature is disabled or Omnimizo exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restoration {
    /// Omnimizo can undo the modification automatically.
    Automatic,
    /// The user must undo part of the change manually; the UI explains what.
    Manual,
    /// The feature does not modify Windows state.
    NotRequired,
}

impl Restoration {
    /// Display label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic restore",
            Self::Manual => "Manual restore required",
            Self::NotRequired => "No system changes",
        }
    }
}

/// Static description of a feature. Runtime state lives in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureMetadata {
    /// Stable identifier.
    pub id: FeatureId,
    /// Display name.
    pub name: String,
    /// Short explanation of what the feature changes.
    pub description: String,
    /// Navigation category.
    pub category: Category,
    /// Backend support level.
    pub availability: Availability,
    /// Restoration capability.
    pub restoration: Restoration,
}

impl FeatureMetadata {
    /// Catalog entry that is not available until a later phase supplies a backend.
    pub fn planned(
        id: &str,
        name: &str,
        description: &str,
        category: Category,
        restoration: Restoration,
    ) -> Self {
        Self {
            id: FeatureId::new(id).expect("catalog feature IDs are valid constants"),
            name: name.into(),
            description: description.into(),
            category,
            availability: Availability::not_implemented(),
            restoration,
        }
    }

    /// Replace the availability level.
    pub fn with_availability(mut self, availability: Availability) -> Self {
        self.availability = availability;
        self
    }
}

/// Runtime lifecycle state of one registered feature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeatureState {
    /// Feature is off.
    Disabled,
    /// Feature is on and its backend reported success.
    Enabled,
    /// The last operation failed. `desired_enabled` preserves whether the persisted desired
    /// state is enabled so failed cleanup can be retried.
    Error {
        /// What went wrong.
        message: String,
        /// Persisted desired state (`true` means Windows may still be modified).
        desired_enabled: bool,
    },
}

impl FeatureState {
    /// Whether the feature is currently applied.
    pub fn is_enabled(&self) -> bool {
        matches!(self, Self::Enabled)
    }

    /// Whether the state is an error.
    pub fn is_error(&self) -> bool {
        matches!(self, Self::Error { .. })
    }

    /// Error message when in the error state.
    pub fn error_message(&self) -> Option<&str> {
        match self {
            Self::Error { message, .. } => Some(message),
            Self::Disabled | Self::Enabled => None,
        }
    }

    /// State that should be persisted as `enabled`.
    pub fn desired_enabled(&self) -> bool {
        match self {
            Self::Disabled => false,
            Self::Enabled => true,
            Self::Error {
                desired_enabled, ..
            } => *desired_enabled,
        }
    }

    /// Short label for the UI.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Disabled => "Disabled",
            Self::Enabled => "Enabled",
            Self::Error { .. } => "Error",
        }
    }
}

/// Failure reported by a feature backend. The registry adds the feature ID.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct RuntimeFailure(pub String);

impl RuntimeFailure {
    /// Construct a runtime failure from a message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Errors produced by registry operations.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FeatureError {
    /// Feature ID violates the naming rules.
    #[error("invalid feature id '{0}'")]
    InvalidId(String),

    /// Two runtime implementations were registered with the same ID.
    #[error("duplicate feature id '{0}'")]
    DuplicateId(String),

    /// No feature with this ID is registered.
    #[error("unknown feature '{0}'")]
    NotFound(String),

    /// The feature is declared unsupported.
    #[error("feature '{id}' is unavailable: {reason}")]
    Unavailable {
        /// Feature ID.
        id: String,
        /// Why it is unavailable.
        reason: String,
    },

    /// The feature has no backend implementation.
    #[error("feature '{0}' has no runtime implementation")]
    NoRuntime(String),

    /// Settings failed feature-owned validation.
    #[error("invalid settings for '{id}': {message}")]
    InvalidSettings {
        /// Feature ID.
        id: String,
        /// Validation message.
        message: String,
    },

    /// A lifecycle operation failed.
    #[error("operation failed for '{id}': {message}")]
    Operation {
        /// Feature ID.
        id: String,
        /// Failure details.
        message: String,
    },

    /// Disabling or restoring failed.
    #[error("restoration failed for '{id}': {message}")]
    Restoration {
        /// Feature ID.
        id: String,
        /// Failure details.
        message: String,
    },
}

/// Named preset for a feature's settings.
#[derive(Debug, Clone, PartialEq)]
pub struct FeaturePreset {
    /// Stable identifier used by the UI and tests.
    pub id: String,
    /// Short button label.
    pub label: String,
    /// Longer explanation shown on hover.
    pub description: String,
    /// Canonical settings JSON applied when the preset is chosen.
    pub settings: Value,
}

impl FeaturePreset {
    /// Construct a preset from static text and canonical settings JSON.
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        description: impl Into<String>,
        settings: Value,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            description: description.into(),
            settings,
        }
    }
}

/// Safe context handed to feature backends. Backends never reach into UI or app state.
pub struct FeatureHost<'a> {
    compatibility: &'a CompatibilityReport,
    paths: &'a AppPaths,
    safe_mode: bool,
    taskbar: Option<&'a mut TaskbarEngine>,
    behavior: Option<&'a mut TaskbarBehaviorEngine>,
    shell_settings: Option<&'a mut ShellSettingsEngine>,
    helper: Option<&'a mut HelperManager>,
}

impl<'a> FeatureHost<'a> {
    /// Construct a host for one operation.
    pub fn new(compatibility: &'a CompatibilityReport, paths: &'a AppPaths) -> Self {
        Self {
            compatibility,
            paths,
            safe_mode: false,
            taskbar: None,
            behavior: None,
            shell_settings: None,
            helper: None,
        }
    }

    /// Mark this host as running in safe mode, where all feature mutations are blocked.
    pub fn with_safe_mode(mut self, safe_mode: bool) -> Self {
        self.safe_mode = safe_mode;
        self
    }

    /// Whether this host belongs to a safe-mode session.
    pub fn is_safe_mode(&self) -> bool {
        self.safe_mode
    }

    /// Attach the shared taskbar appearance engine.
    pub fn with_taskbar(mut self, taskbar: &'a mut TaskbarEngine) -> Self {
        self.taskbar = Some(taskbar);
        self
    }

    /// Attach the shared taskbar behavior engine.
    pub fn with_behavior(mut self, behavior: &'a mut TaskbarBehaviorEngine) -> Self {
        self.behavior = Some(behavior);
        self
    }

    /// Attach the shared Start menu and File Explorer settings engine.
    pub fn with_shell_settings(mut self, shell_settings: &'a mut ShellSettingsEngine) -> Self {
        self.shell_settings = Some(shell_settings);
        self
    }

    /// Attach the shared in-process helper manager.
    pub fn with_helper(mut self, helper: &'a mut HelperManager) -> Self {
        self.helper = Some(helper);
        self
    }

    /// Mutable access to the shared taskbar appearance engine when one is attached.
    pub fn taskbar_mut(&mut self) -> Option<&mut TaskbarEngine> {
        self.taskbar.as_deref_mut()
    }

    /// Mutable access to the shared taskbar behavior engine when one is attached.
    pub fn behavior_mut(&mut self) -> Option<&mut TaskbarBehaviorEngine> {
        self.behavior.as_deref_mut()
    }

    /// Mutable access to the shell settings engine when one is attached.
    pub fn shell_settings_mut(&mut self) -> Option<&mut ShellSettingsEngine> {
        self.shell_settings.as_deref_mut()
    }

    /// Mutable access to the helper manager when one is attached.
    pub fn helper_mut(&mut self) -> Option<&mut HelperManager> {
        self.helper.as_deref_mut()
    }

    /// Current OS compatibility report.
    pub fn compatibility(&self) -> &CompatibilityReport {
        self.compatibility
    }

    /// Per-user application paths.
    pub fn paths(&self) -> &AppPaths {
        self.paths
    }

    /// Why feature modifications are currently blocked, if they are.
    pub fn modification_block_reason(&self) -> Option<String> {
        if self.safe_mode {
            Some("safe mode is active; feature changes are disabled".into())
        } else if !self.compatibility.is_supported() {
            Some(format!(
                "this Windows environment is not supported: {}",
                self.compatibility.tier.detail()
            ))
        } else {
            None
        }
    }

    /// Whether state-changing feature operations are allowed right now.
    pub fn modifications_allowed(&self) -> bool {
        self.modification_block_reason().is_none()
    }
}

/// Backend contract for a native feature.
///
/// Settings cross this boundary as JSON so the registry stays type-erased. Each backend
/// deserializes into its own typed settings struct inside `validate_settings` and the
/// lifecycle methods. Implementations must leave Windows unchanged when `enable` fails,
/// undo their changes in `disable`, and make `restore` safe to call repeatedly and after a
/// failed operation.
pub trait FeatureRuntime: Send {
    /// Default settings for a fresh configuration.
    fn default_settings(&self) -> Value {
        Value::Object(serde_json::Map::new())
    }

    /// Validate and normalize settings, returning the canonical value to persist.
    fn validate_settings(&self, settings: &Value) -> Result<Value, String> {
        Ok(settings.clone())
    }

    /// Named presets offered by the detail page for quick configuration.
    fn presets(&self) -> Vec<FeaturePreset> {
        Vec::new()
    }

    /// Enable the feature and apply the supplied settings.
    fn enable(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure>;

    /// Apply changed settings while enabled. Defaults to a fresh enable.
    fn apply(
        &mut self,
        settings: &Value,
        host: &mut FeatureHost<'_>,
    ) -> Result<(), RuntimeFailure> {
        self.enable(settings, host)
    }

    /// Revert the modification and release resources.
    fn disable(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure>;

    /// Best-effort cleanup called after failures and on shutdown. Must be idempotent.
    fn restore(&mut self, host: &mut FeatureHost<'_>) -> Result<(), RuntimeFailure> {
        self.disable(host)
    }
}
