//! Phase 2 interface: sidebar, dashboard, feature pages, appearance, import/export.
//!
//! Pages only mutate [`UiState`] (a working copy of the configuration) and return
//! [`Action`] values for operations that need the feature registry or host. The
//! application layer in `app.rs` owns the registry, debounced autosave, and shutdown.

mod dashboard;
mod detail;
mod profiles;
mod settings;
mod sidebar;
mod widgets;

use std::time::Instant;

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke, Ui};

use crate::config::{AppConfig, LoadStatus, ThemeMode, UiConfig};
use crate::features::{Category, FeatureIssue, FeatureRegistry};
use crate::platform::taskbar::TapStatus;
use crate::platform::{CompatibilityReport, UpdateState};
use crate::runtime::{AppPaths, SafeModeInfo};
use crate::theme::Palette;

/// Current page in the main content area.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Page {
    /// Overview with stats, categories, and favorites.
    Dashboard,
    /// Pinned features.
    Favorites,
    /// Saved feature-set profiles.
    Profiles,
    /// Features belonging to one category.
    Category(Category),
    /// Detail page for one feature ID.
    Feature(String),
    /// Appearance, configuration export/import.
    Settings,
    /// Compatibility and diagnostics.
    Diagnostics,
}

impl Page {
    /// Breadcrumb/top-bar label for the page.
    pub fn title(&self, registry: &FeatureRegistry) -> String {
        match self {
            Self::Dashboard => "Dashboard".into(),
            Self::Favorites => "Favorites".into(),
            Self::Profiles => "Profiles".into(),
            Self::Category(category) => category.label().into(),
            Self::Feature(id) => registry
                .get(id)
                .map(|entry| entry.metadata().name.clone())
                .unwrap_or(String::from("Unknown feature")),
            Self::Settings => "Settings".into(),
            Self::Diagnostics => "System & diagnostics".into(),
        }
    }

    /// Whether the top bar shows the feature search field.
    pub fn supports_search(&self) -> bool {
        matches!(self, Self::Dashboard | Self::Favorites | Self::Category(_))
    }
}

/// Semantic tone of a transient interface notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// Neutral information.
    Info,
    /// Operation succeeded.
    Success,
    /// Operation succeeded with caveats.
    Warning,
    /// Operation failed.
    Error,
}

/// One transient message shown at the top of the content area.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Tone and colour.
    pub kind: NoticeKind,
    /// Message text.
    pub text: String,
}

/// Operations the UI asks the application layer to perform.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Enable or disable a feature through the registry.
    ToggleFeature {
        /// Feature ID.
        id: String,
        /// Requested desired state.
        enabled: bool,
    },
    /// Reset a feature's settings to its backend defaults.
    ResetFeatureSettings {
        /// Feature ID.
        id: String,
    },
    /// Replace a feature's settings, for example when applying a preset.
    UpdateFeatureSettings {
        /// Feature ID.
        id: String,
        /// Canonical settings payload supplied by the backend preset.
        settings: serde_json::Value,
    },
    /// Save the current feature states and settings under a profile name.
    SaveProfile {
        /// User-entered profile name.
        name: String,
    },
    /// Restore active features and apply a saved profile.
    ApplyProfile {
        /// Saved profile name.
        name: String,
    },
    /// Delete a saved profile.
    DeleteProfile {
        /// Saved profile name.
        name: String,
    },
    /// Apply a parsed, migrated imported configuration.
    ApplyImported(AppConfig),
    /// Flush the pending configuration save immediately.
    SaveNow,
    /// Leave safe mode and apply the stored configuration.
    LeaveSafeMode,
    /// Start a manual GitHub release check.
    CheckForUpdates,
    /// Enable or disable the per-user Windows startup registration.
    SetStartWithWindows {
        /// Requested startup state.
        enabled: bool,
    },
}

/// Working copy of configuration and per-window interface state.
pub struct UiState {
    /// Configuration being edited; autosaved through `app.rs`.
    pub config: AppConfig,
    /// Active page.
    pub page: Page,
    /// Feature search query.
    pub search: String,
    /// Profile name being edited on the Profiles page.
    pub profile_name: String,
    /// Import/export text box contents.
    pub import_text: String,
    /// Path used by the file export/import buttons.
    pub import_path: String,
    /// Transient notice shown at the top of the content area.
    pub notice: Option<Notice>,
    /// Whether `config` has unsaved edits.
    pub dirty: bool,
    /// Time of the most recent edit, used for autosave debounce.
    pub last_edit: Option<Instant>,
    /// Last save failure, if any.
    pub save_error: Option<String>,
    /// Time of the most recent successful save.
    pub saved_at: Option<Instant>,
}

impl UiState {
    /// Create interface state for a freshly loaded or migrated configuration.
    pub fn new(config: AppConfig, default_export_path: String) -> Self {
        Self {
            config,
            page: Page::Dashboard,
            search: String::new(),
            profile_name: String::new(),
            import_text: String::new(),
            import_path: default_export_path,
            notice: None,
            dirty: false,
            last_edit: None,
            save_error: None,
            saved_at: None,
        }
    }

    /// Record an edit that must be persisted after the debounce interval.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        self.last_edit = Some(Instant::now());
        self.save_error = None;
    }

    /// Show a transient notice.
    pub fn set_notice(&mut self, kind: NoticeKind, text: impl Into<String>) {
        self.notice = Some(Notice {
            kind,
            text: text.into(),
        });
    }

    /// Change the theme preference if needed.
    pub fn set_theme(&mut self, theme: ThemeMode) {
        if self.config.ui.theme != theme {
            self.config.ui.theme = theme;
            self.mark_dirty();
        }
    }

    /// Change or clear the custom accent colour if needed.
    pub fn set_accent(&mut self, accent: Option<[u8; 3]>) {
        if self.config.ui.accent != accent {
            self.config.ui.accent = accent;
            self.mark_dirty();
        }
    }

    /// Toggle whether a feature is pinned to favorites.
    pub fn toggle_favorite(&mut self, id: &str) {
        if !self.config.ui.favorites.remove(id) {
            self.config.ui.favorites.insert(id.to_owned());
        }
        self.mark_dirty();
    }

    /// Whether a feature is pinned.
    pub fn is_favorite(&self, id: &str) -> bool {
        self.config.ui.favorites.contains(id)
    }

    /// Restore default appearance preferences while keeping favorites.
    pub fn reset_appearance(&mut self) {
        let defaults = UiConfig::default();
        self.config.ui.theme = defaults.theme;
        self.config.ui.accent = defaults.accent;
        self.mark_dirty();
    }
}

/// Read-only application state shared with page renderers.
pub(crate) struct UiView<'a> {
    pub registry: &'a FeatureRegistry,
    pub compatibility: &'a CompatibilityReport,
    pub paths: &'a AppPaths,
    pub load_status: &'a LoadStatus,
    pub warnings: &'a [String],
    pub issues: &'a [FeatureIssue],
    pub safe_mode: Option<&'a SafeModeInfo>,
    pub update_state: &'a UpdateState,
    pub tap_status: &'a TapStatus,
}

/// Render the whole window: sidebar plus the active page.
pub(crate) fn render(
    ui: &mut Ui,
    state: &mut UiState,
    view: &UiView<'_>,
    palette: Palette,
) -> Option<Action> {
    let mut action = None;

    let sidebar_frame = egui::Frame::new()
        .fill(palette.sidebar)
        .inner_margin(Margin::same(0));
    egui::Panel::left("omnimizo_sidebar")
        .exact_size(236.0)
        .resizable(false)
        .frame(sidebar_frame)
        .show(ui, |ui| {
            if let Some(sidebar_action) = sidebar::show(ui, state, view, palette) {
                action = Some(sidebar_action);
            }
        });

    let central_frame = egui::Frame::new()
        .fill(palette.bg)
        .inner_margin(Margin::same(0));
    let page_key = state.page.clone();
    egui::CentralPanel::default()
        .frame(central_frame)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("omnimizo_page", page_key))
                .show(ui, |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin::symmetric(26, 22))
                        .show(ui, |ui| {
                            top_bar(ui, state, view, palette);

                            if let Some(safe_mode) = view.safe_mode {
                                if let Some(safe_action) = safe_mode_banner(ui, palette, safe_mode)
                                {
                                    action = Some(safe_action);
                                }
                                ui.add_space(8.0);
                            }

                            if let Some(error) = state.save_error.clone() {
                                widgets::card(palette, 12)
                                    .fill(widgets::with_alpha(palette.danger, 24))
                                    .stroke(Stroke::new(1.0, palette.danger))
                                    .show(ui, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new(error).color(palette.text));
                                            if widgets::small_button(
                                                ui,
                                                palette,
                                                "Retry save",
                                                false,
                                            )
                                            .clicked()
                                            {
                                                action = Some(Action::SaveNow);
                                            }
                                        });
                                    });
                                ui.add_space(8.0);
                            }

                            if let Some(notice) = state.notice.clone() {
                                notice_banner(ui, state, palette, &notice);
                                ui.add_space(8.0);
                            }

                            let page = state.page.clone();
                            let page_action = match page {
                                Page::Dashboard => {
                                    dashboard::show_dashboard(ui, palette, state, view)
                                }
                                Page::Favorites => {
                                    dashboard::show_favorites(ui, palette, state, view)
                                }
                                Page::Profiles => profiles::show(ui, palette, state, view),
                                Page::Category(category) => {
                                    dashboard::show_category(ui, palette, state, view, category)
                                }
                                Page::Feature(id) => detail::show(ui, palette, state, view, &id),
                                Page::Settings => settings::show(ui, palette, state, view),
                                Page::Diagnostics => {
                                    settings::show_diagnostics(ui, palette, state, view)
                                }
                            };
                            if let Some(page_action) = page_action {
                                action = Some(page_action);
                            }
                        });
                });
        });

    action
}

fn top_bar(ui: &mut Ui, state: &mut UiState, view: &UiView<'_>, palette: Palette) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(state.page.title(view.registry))
                .size(20.0)
                .strong()
                .color(palette.text),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if view.safe_mode.is_some() {
                widgets::pill(
                    ui,
                    "Safe mode",
                    palette.warning,
                    widgets::with_alpha(palette.warning, 32),
                );
            }
            if state.dirty && state.save_error.is_none() {
                widgets::pill(ui, "Saving...", palette.secondary, palette.elevated);
            } else if state.save_error.is_some() {
                widgets::pill(
                    ui,
                    "Save failed",
                    palette.danger,
                    widgets::with_alpha(palette.danger, 32),
                );
            } else {
                widgets::pill(
                    ui,
                    "Saved",
                    palette.success,
                    widgets::with_alpha(palette.success, 32),
                );
            }
            if state.page.supports_search() {
                let width = (ui.available_width() - 130.0).clamp(180.0, 340.0);
                widgets::search_field(ui, palette, &mut state.search, width);
            }
        });
    });
    ui.add_space(14.0);
}

fn safe_mode_banner(ui: &mut Ui, palette: Palette, safe_mode: &SafeModeInfo) -> Option<Action> {
    let mut action = None;
    let tone = palette.warning;
    egui::Frame::new()
        .fill(widgets::with_alpha(tone, 24))
        .stroke(Stroke::new(1.0, widgets::with_alpha(tone, 110)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                widgets::status_dot(ui, tone);
                ui.label(
                    RichText::new("Safe mode active")
                        .strong()
                        .color(palette.text),
                );
                ui.label(RichText::new(safe_mode.message.as_str()).color(palette.text));
            });
            if !safe_mode.recovered_features.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Disabled after crash recovery: {}",
                        safe_mode.recovered_features.join(", ")
                    ))
                    .size(12.0)
                    .color(palette.text),
                );
            }
            ui.add_space(6.0);
            if widgets::secondary_button(ui, palette, "Leave safe mode").clicked() {
                action = Some(Action::LeaveSafeMode);
            }
        });
    action
}

fn notice_banner(ui: &mut Ui, state: &mut UiState, palette: Palette, notice: &Notice) {
    let tone = match notice.kind {
        NoticeKind::Info => palette.accent,
        NoticeKind::Success => palette.success,
        NoticeKind::Warning => palette.warning,
        NoticeKind::Error => palette.danger,
    };
    let frame = egui::Frame::new()
        .fill(widgets::with_alpha(tone, 26))
        .stroke(Stroke::new(1.0, widgets::with_alpha(tone, 100)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(12, 10));
    frame.show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            widgets::status_dot(ui, tone);
            ui.label(RichText::new(notice.text.as_str()).color(palette.text));
            if widgets::small_button(ui, palette, "Dismiss", false).clicked() {
                state.notice = None;
            }
        });
    });
}
