//! Appearance settings, configuration transfer, and system diagnostics pages.

use std::path::Path;

use eframe::egui::{self, CornerRadius, Frame, Label, Margin, RichText, Stroke, Ui};

use super::widgets;
use super::{Action, NoticeKind, UiState, UiView};
use crate::config::{ThemeMode, export_to_path, import_from_path, parse_import, to_json_string};
use crate::theme::{ACCENT_PRESETS, DEFAULT_ACCENT, Palette, accent_rgb};

/// Appearance and configuration transfer settings.
pub(super) fn show(
    ui: &mut Ui,
    palette: Palette,
    state: &mut UiState,
    view: &UiView<'_>,
) -> Option<Action> {
    let mut action = None;
    widgets::page_heading(
        ui,
        palette,
        "Settings",
        "Personalize Omnimizo and manage your configuration.",
    );
    appearance_card(ui, palette, state);
    ui.add_space(14.0);
    general_card(ui, palette, state, &mut action);
    ui.add_space(14.0);
    updates_card(ui, palette, view, &mut action);
    ui.add_space(14.0);
    configuration_card(ui, palette, state, view, &mut action);
    ui.add_space(14.0);
    transfer_card(ui, palette, state, view, &mut action);
    action
}

fn general_card(ui: &mut Ui, palette: Palette, state: &mut UiState, action: &mut Option<Action>) {
    widgets::section_label(ui, palette, "General");
    ui.add_space(4.0);
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("Windows integration")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(6.0);

        let startup_enabled = state.config.general.start_with_windows;
        ui.horizontal(|ui| {
            if widgets::toggle_switch(ui, palette, startup_enabled, true).clicked() {
                *action = Some(Action::SetStartWithWindows {
                    enabled: !startup_enabled,
                });
            }
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Start with Windows")
                        .size(13.0)
                        .strong()
                        .color(palette.text),
                );
                ui.label(
                    RichText::new(
                        "Launch Omnimizo automatically when you sign in to Windows.",
                    )
                    .size(11.0)
                    .color(palette.secondary),
                );
            });
        });

        ui.add_space(8.0);
        let close_to_tray = state.config.general.close_to_tray;
        ui.horizontal(|ui| {
            if widgets::toggle_switch(ui, palette, close_to_tray, true).clicked() {
                state.config.general.close_to_tray = !close_to_tray;
                state.mark_dirty();
            }
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Close to notification area")
                        .size(13.0)
                        .strong()
                        .color(palette.text),
                );
                ui.label(
                    RichText::new(
                        "Keep Omnimizo running in the tray when the window is closed.",
                    )
                    .size(11.0)
                    .color(palette.secondary),
                );
            });
        });

        ui.add_space(8.0);
        let check_updates = state.config.general.check_updates_on_startup;
        ui.horizontal(|ui| {
            if widgets::toggle_switch(ui, palette, check_updates, true).clicked() {
                state.config.general.check_updates_on_startup = !check_updates;
                state.mark_dirty();
            }
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Check for updates at startup")
                        .size(13.0)
                        .strong()
                        .color(palette.text),
                );
                ui.label(
                    RichText::new(
                        "Opt in to a background check of the public GitHub release feed. Nothing is downloaded or installed automatically.",
                    )
                    .size(11.0)
                    .color(palette.secondary),
                );
            });
        });
    });
}

fn updates_card(ui: &mut Ui, palette: Palette, view: &UiView<'_>, action: &mut Option<Action>) {
    widgets::section_label(ui, palette, "Updates");
    ui.add_space(4.0);
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new(format!(
                "Current version: {}",
                env!("CARGO_PKG_VERSION")
            ))
            .size(14.0)
            .strong()
            .color(palette.text),
        );
        ui.add_space(4.0);
        match view.update_state {
            crate::platform::UpdateState::Idle => {
                ui.label(
                    RichText::new(
                        "No update check has run in this session. Omnimizo never downloads or installs updates on its own.",
                    )
                    .size(12.0)
                    .color(palette.secondary),
                );
            }
            crate::platform::UpdateState::Checking => {
                ui.label(
                    RichText::new("Checking GitHub for the latest release...")
                        .size(12.0)
                        .color(palette.secondary),
                );
            }
            crate::platform::UpdateState::UpToDate { latest, release_url, .. } => {
                ui.label(
                    RichText::new(format!(
                        "Omnimizo is up to date (latest published release: {latest})."
                    ))
                    .size(12.0)
                    .color(palette.success),
                );
                ui.add_space(4.0);
                if widgets::secondary_button(ui, palette, "Open release page").clicked() {
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(release_url.as_str()));
                }
            }
            crate::platform::UpdateState::Available {
                latest,
                release_url,
                notes,
                ..
            } => {
                ui.label(
                    RichText::new(format!(
                        "Omnimizo {latest} is available. Download it manually from GitHub; nothing is installed automatically."
                    ))
                    .size(12.0)
                    .color(palette.accent),
                );
                ui.add_space(4.0);
                if widgets::secondary_button(ui, palette, "Open release page").clicked() {
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(release_url.as_str()));
                }
                if !notes.trim().is_empty() {
                    ui.add_space(6.0);
                    ui.add(
                        Label::new(
                            RichText::new(notes.trim())
                                .size(11.0)
                                .color(palette.secondary),
                        )
                        .wrap(),
                    );
                }
            }
            crate::platform::UpdateState::Failed { message } => {
                ui.add(
                    Label::new(
                        RichText::new(format!("Update check failed: {message}"))
                            .size(12.0)
                            .color(palette.danger),
                    )
                    .wrap(),
                );
            }
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let checking = view.update_state.is_checking();
            if widgets::primary_button(ui, palette, "Check for updates").clicked() && !checking {
                *action = Some(Action::CheckForUpdates);
            }
            ui.label(
                RichText::new("Read-only check against the public GitHub releases API.")
                    .size(11.0)
                    .color(palette.secondary),
            );
        });
    });
}

fn appearance_card(ui: &mut Ui, palette: Palette, state: &mut UiState) {
    widgets::section_label(ui, palette, "Appearance");
    ui.add_space(4.0);
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("Theme")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(2.0);
        ui.add(
            Label::new(
                RichText::new("Choose a fixed palette or follow the Windows app theme.")
                    .size(12.0)
                    .color(palette.secondary),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for mode in ThemeMode::ALL {
                let selected = state.config.ui.theme == mode;
                if widgets::small_button(ui, palette, mode.label(), selected).clicked() {
                    state.set_theme(mode);
                }
            }
        });

        ui.add_space(14.0);
        ui.label(
            RichText::new("Accent color")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new("Used for highlights, switches, and selected controls.")
                .size(12.0)
                .color(palette.secondary),
        );
        ui.add_space(6.0);
        let current = accent_rgb(state.config.ui.accent);
        ui.horizontal_wrapped(|ui| {
            for preset in ACCENT_PRESETS {
                let selected = current == preset.rgb;
                let response = widgets::accent_swatch(ui, palette, preset.rgb, selected)
                    .on_hover_text(format!(
                        "{} (#{:02X}{:02X}{:02X})",
                        preset.name, preset.rgb[0], preset.rgb[1], preset.rgb[2]
                    ));
                if response.clicked() {
                    let accent = if preset.rgb == DEFAULT_ACCENT {
                        None
                    } else {
                        Some(preset.rgb)
                    };
                    state.set_accent(accent);
                }
            }
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let mut rgb = accent_rgb(state.config.ui.accent);
            ui.label(RichText::new("Custom color").size(12.0).color(palette.text));
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                state.set_accent(Some(rgb));
            }
            ui.label(
                RichText::new(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]))
                    .size(11.0)
                    .monospace()
                    .color(palette.secondary),
            );
        });

        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            if widgets::secondary_button(ui, palette, "Reset appearance").clicked() {
                state.reset_appearance();
                state.set_notice(NoticeKind::Success, "Appearance reset to defaults.");
            }
            ui.label(
                RichText::new(format!(
                    "Active theme: {} · Accent: #{:02X}{:02X}{:02X}",
                    state.config.ui.theme.label(),
                    current[0],
                    current[1],
                    current[2]
                ))
                .size(11.0)
                .color(palette.secondary),
            );
        });
    });
}

fn configuration_card(
    ui: &mut Ui,
    palette: Palette,
    state: &mut UiState,
    view: &UiView<'_>,
    action: &mut Option<Action>,
) {
    widgets::section_label(ui, palette, "Configuration");
    ui.add_space(4.0);
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("Files")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(2.0);
        ui.add(
            Label::new(
                RichText::new(
                    "Omnimizo stores per-user configuration in Roaming AppData and keeps a last-valid backup beside it.",
                )
                .size(12.0)
                .color(palette.secondary),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        path_row(
            ui,
            palette,
            "Configuration file",
            &view.paths.config_file().display().to_string(),
        );
        path_row(
            ui,
            palette,
            "Last valid backup",
            &view.paths.backup_file().display().to_string(),
        );
        path_row(
            ui,
            palette,
            "Recovery journal",
            &view.paths.recovery_journal_file().display().to_string(),
        );
        path_row(
            ui,
            palette,
            "Diagnostic logs",
            &view.paths.log_dir().display().to_string(),
        );

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if widgets::primary_button(ui, palette, "Save now").clicked() {
                *action = Some(Action::SaveNow);
            }
            let status = if state.save_error.is_some() {
                "The last save failed. Your changes are still in memory; use Save now to retry."
            } else if state.dirty {
                "Changes are saved automatically after a short pause."
            } else {
                "Everything is saved."
            };
            ui.label(
                RichText::new(status)
                    .size(12.0)
                    .color(palette.secondary),
            );
        });
    });
}

fn transfer_card(
    ui: &mut Ui,
    palette: Palette,
    state: &mut UiState,
    view: &UiView<'_>,
    action: &mut Option<Action>,
) {
    widgets::section_label(ui, palette, "Export and import");
    ui.add_space(4.0);
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("Export")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(2.0);
        ui.add(
            Label::new(
                RichText::new(
                    "Create a portable snapshot of appearance settings, favorites, and feature configuration. Exporting to an existing file replaces it.",
                )
                .size(12.0)
                .color(palette.secondary),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if widgets::primary_button(ui, palette, "Copy JSON to clipboard").clicked() {
                match to_json_string(&state.config) {
                    Ok(json) => {
                        ui.ctx().copy_text(json);
                        state.set_notice(
                            NoticeKind::Success,
                            "Configuration JSON copied to the clipboard.",
                        );
                    }
                    Err(error) => state.set_notice(
                        NoticeKind::Error,
                        format!("Could not export the configuration: {error}"),
                    ),
                }
            }
            if widgets::secondary_button(ui, palette, "Show JSON in the text box").clicked() {
                match to_json_string(&state.config) {
                    Ok(json) => {
                        state.import_text = json;
                        state.set_notice(
                            NoticeKind::Info,
                            "Current configuration placed in the import text box.",
                        );
                    }
                    Err(error) => state.set_notice(
                        NoticeKind::Error,
                        format!("Could not export the configuration: {error}"),
                    ),
                }
            }
        });

        ui.add_space(12.0);
        ui.label(
            RichText::new("File path")
                .size(12.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(3.0);
        ui.add(
            egui::TextEdit::singleline(&mut state.import_path)
                .desired_width(ui.available_width())
                .frame(text_input_frame(palette)),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if widgets::secondary_button(ui, palette, "Export to file").clicked() {
                let path = state.import_path.trim().to_owned();
                if path.is_empty() {
                    state.set_notice(NoticeKind::Error, "Enter a file path before exporting.");
                } else {
                    match export_to_path(Path::new(&path), &state.config) {
                        Ok(()) => state.set_notice(
                            NoticeKind::Success,
                            format!("Exported configuration to {path}."),
                        ),
                        Err(error) => state.set_notice(
                            NoticeKind::Error,
                            format!("Export failed: {error}"),
                        ),
                    }
                }
            }
            let import_file = widgets::secondary_button(ui, palette, "Import from file");
            let import_file = if view.safe_mode.is_some() {
                import_file.on_hover_text("Locked while safe mode is active.")
            } else {
                import_file
            };
            if import_file.clicked() && view.safe_mode.is_none() {
                let path = state.import_path.trim().to_owned();
                if path.is_empty() {
                    state.set_notice(NoticeKind::Error, "Enter a file path before importing.");
                } else {
                    match import_from_path(Path::new(&path)) {
                        Ok(config) => *action = Some(Action::ApplyImported(config)),
                        Err(error) => state.set_notice(
                            NoticeKind::Error,
                            format!("Import failed: {error}"),
                        ),
                    }
                }
            }
        });

        ui.add_space(16.0);
        ui.label(
            RichText::new("Import from text")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(2.0);
        ui.add(
            Label::new(
                RichText::new(
                    "Paste exported JSON and apply it. Older schema versions are migrated automatically; unsupported enabled features are turned off and reported.",
                )
                .size(12.0)
                .color(palette.secondary),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.add(
            egui::TextEdit::multiline(&mut state.import_text)
                .desired_rows(6)
                .desired_width(ui.available_width())
                .hint_text("Paste an Omnimizo export here...")
                .font(egui::TextStyle::Monospace)
                .frame(text_input_frame(palette)),
        );
        ui.add_space(6.0);
        if view.safe_mode.is_some() {
            ui.add(
                Label::new(
                    RichText::new(
                        "Import is locked while safe mode is active. Leave safe mode before applying imported configuration.",
                    )
                    .size(12.0)
                    .color(palette.warning),
                )
                .wrap(),
            );
            ui.add_space(4.0);
        }
        ui.horizontal_wrapped(|ui| {
            let apply_json = widgets::primary_button(ui, palette, "Apply pasted JSON");
            let apply_json = if view.safe_mode.is_some() {
                apply_json.on_hover_text("Locked while safe mode is active.")
            } else {
                apply_json
            };
            if apply_json.clicked() && view.safe_mode.is_none() {
                let text = state.import_text.trim();
                if text.is_empty() {
                    state.set_notice(
                        NoticeKind::Error,
                        "Paste exported JSON into the text box first.",
                    );
                } else {
                    match parse_import(text) {
                        Ok(config) => *action = Some(Action::ApplyImported(config)),
                        Err(error) => state.set_notice(
                            NoticeKind::Error,
                            format!("Import failed: {error}"),
                        ),
                    }
                }
            }
            if widgets::secondary_button(ui, palette, "Clear text").clicked() {
                state.import_text.clear();
            }
        });
    });
}

fn text_input_frame(palette: Palette) -> Frame {
    Frame::new()
        .fill(palette.elevated)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(10, 8))
}

fn path_row(ui: &mut Ui, palette: Palette, label: &str, value: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(label)
            .size(11.0)
            .strong()
            .color(palette.secondary),
    );
    ui.add(
        Label::new(
            RichText::new(value)
                .size(11.0)
                .monospace()
                .color(palette.text),
        )
        .wrap(),
    );
}

/// Compatibility, configuration health, and feature runtime details.
pub(super) fn show_diagnostics(
    ui: &mut Ui,
    palette: Palette,
    state: &mut UiState,
    view: &UiView<'_>,
) -> Option<Action> {
    let mut action = None;
    widgets::page_heading(
        ui,
        palette,
        "System and diagnostics",
        "Compatibility, configuration health, and feature status for this machine.",
    );
    if let Some(safe_mode) = view.safe_mode {
        safe_mode_card(ui, palette, safe_mode, &mut action);
        ui.add_space(12.0);
    }
    compatibility_card(ui, palette, view);
    ui.add_space(12.0);
    feature_summary_card(ui, palette, view);
    ui.add_space(12.0);
    helper_card(ui, palette, view);
    ui.add_space(12.0);
    configuration_health_card(ui, palette, state, view);
    ui.add_space(12.0);
    active_features_card(ui, palette, view);
    action
}

fn safe_mode_card(
    ui: &mut Ui,
    palette: Palette,
    safe_mode: &crate::runtime::SafeModeInfo,
    action: &mut Option<Action>,
) {
    widgets::card(palette, 18)
        .fill(widgets::with_alpha(palette.warning, 20))
        .stroke(Stroke::new(1.0, widgets::with_alpha(palette.warning, 100)))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("Safe mode")
                    .size(14.0)
                    .strong()
                    .color(palette.warning),
            );
            ui.add_space(4.0);
            ui.add(
                Label::new(
                    RichText::new(safe_mode.message.as_str())
                        .size(12.0)
                        .color(palette.text),
                )
                .wrap(),
            );
            if !safe_mode.recovered_features.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Features disabled during crash recovery")
                        .size(12.0)
                        .strong()
                        .color(palette.text),
                );
                for id in &safe_mode.recovered_features {
                    ui.label(
                        RichText::new(format!("- {id}"))
                            .size(12.0)
                            .color(palette.text),
                    );
                }
            }
            ui.add_space(8.0);
            if widgets::primary_button(ui, palette, "Leave safe mode").clicked() {
                *action = Some(Action::LeaveSafeMode);
            }
        });
}

fn compatibility_card(ui: &mut Ui, palette: Palette, view: &UiView<'_>) {
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("This PC")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let color = if view.compatibility.is_supported() {
                palette.success
            } else {
                palette.danger
            };
            widgets::pill(
                ui,
                view.compatibility.tier.label(),
                color,
                widgets::with_alpha(color, 32),
            );
            ui.label(
                RichText::new(view.compatibility.environment_label())
                    .size(13.0)
                    .color(palette.text),
            );
        });
        ui.add_space(6.0);
        ui.add(
            Label::new(
                RichText::new(view.compatibility.tier.detail())
                    .size(12.0)
                    .color(palette.secondary),
            )
            .wrap(),
        );
    });
}

fn feature_summary_card(ui: &mut Ui, palette: Palette, view: &UiView<'_>) {
    let errors = view
        .registry
        .iter()
        .filter(|entry| entry.state().is_error())
        .count();
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("Features")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            widgets::pill(
                ui,
                format!("{} in catalog", view.registry.len()),
                palette.text,
                palette.elevated,
            );
            widgets::pill(
                ui,
                format!("{} available", view.registry.operational_count()),
                palette.success,
                widgets::with_alpha(palette.success, 32),
            );
            widgets::pill(
                ui,
                format!("{} enabled", view.registry.enabled_count()),
                palette.accent,
                widgets::with_alpha(palette.accent, 32),
            );
            widgets::pill(
                ui,
                format!("{} unavailable", view.registry.unavailable_count()),
                palette.secondary,
                palette.elevated,
            );
            if errors > 0 {
                widgets::pill(
                    ui,
                    format!("{errors} error{}", if errors == 1 { "" } else { "s" }),
                    palette.danger,
                    widgets::with_alpha(palette.danger, 32),
                );
            }
        });
        ui.add_space(6.0);
        if view.registry.operational_count() == 0 {
            ui.add(
                Label::new(
                    RichText::new(
                        "This build has no shell modification backends attached yet. Every catalog feature is listed so you can inspect it, but unavailable controls stay disabled instead of pretending to work.",
                    )
                    .size(12.0)
                    .color(palette.secondary),
                )
                .wrap(),
            );
        } else {
            ui.add(
                Label::new(
                    RichText::new(
                        "A feature counts as available only when a real backend is attached and compatibility checks pass. Anything else is shown with its reason and disabled.",
                    )
                    .size(12.0)
                    .color(palette.secondary),
                )
                .wrap(),
            );
        }
    });
}

fn helper_card(ui: &mut Ui, palette: Palette, view: &UiView<'_>) {
    let info = crate::platform::helper::embedded_info();
    let tap = view.tap_status;
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("In-process helper")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if info.embedded {
                widgets::pill(
                    ui,
                    "Embedded",
                    palette.success,
                    widgets::with_alpha(palette.success, 32),
                );
            } else {
                widgets::pill(
                    ui,
                    "Not embedded",
                    palette.warning,
                    widgets::with_alpha(palette.warning, 32),
                );
            }
            widgets::pill(
                ui,
                format!("ABI {}", info.abi_version),
                palette.text,
                palette.elevated,
            );
            if info.embedded {
                widgets::pill(
                    ui,
                    format!("{} KiB", info.size.div_ceil(1024)),
                    palette.text,
                    palette.elevated,
                );
            }
        });
        ui.add_space(6.0);
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let tone = match tap.kind {
                crate::platform::taskbar::TapStatusKind::Active => palette.success,
                crate::platform::taskbar::TapStatusKind::Initializing => palette.warning,
                crate::platform::taskbar::TapStatusKind::Error => palette.danger,
                crate::platform::taskbar::TapStatusKind::Idle => palette.secondary,
            };
            widgets::status_dot(ui, tone);
            ui.label(
                RichText::new(format!(
                    "XAML taskbar hook: {} ({} layer(s), HRESULT 0x{:08X})",
                    tap.kind.label(),
                    tap.elements_found,
                    tap.last_hresult as u32
                ))
                .size(12.0)
                .color(palette.text),
            );
        });
        if let Some(error) = &tap.error {
            ui.add(
                Label::new(
                    RichText::new(error.as_str())
                        .size(11.0)
                        .color(palette.danger),
                )
                .wrap(),
            );
        }
        ui.add_space(4.0);
        let message = if info.embedded {
            "Omnimizo embeds its own helper DLL for the Windows 11 XAML taskbar transparency hook. It attaches to Explorer when a taskbar background feature is active, hides the opaque XAML fill/border layers so composition effects show through, and restores original opacities on disable or exit."
        } else {
            "This build was compiled without omnimizo_helper.dll. Helper-backed features stay unavailable until the helper is built and the app is rebuilt."
        };
        ui.add(Label::new(RichText::new(message).size(12.0).color(palette.secondary)).wrap());
    });
}

fn configuration_health_card(ui: &mut Ui, palette: Palette, state: &UiState, view: &UiView<'_>) {
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("Configuration health")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(4.0);
        match view.load_status.message() {
            Some(message) => {
                ui.add(Label::new(RichText::new(message).size(12.0).color(palette.warning)).wrap());
            }
            None => {
                ui.label(
                    RichText::new("Configuration loaded normally.")
                        .size(12.0)
                        .color(palette.secondary),
                );
            }
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "Schema version {} · Omnimizo {}",
                state.config.schema_version,
                env!("CARGO_PKG_VERSION")
            ))
            .size(11.0)
            .color(palette.secondary),
        );

        if !view.warnings.is_empty() {
            ui.add_space(8.0);
            widgets::section_label(ui, palette, "Startup warnings");
            for warning in view.warnings {
                ui.add(
                    Label::new(
                        RichText::new(format!("- {warning}"))
                            .size(12.0)
                            .color(palette.text),
                    )
                    .wrap(),
                );
            }
        }
        if !view.issues.is_empty() {
            ui.add_space(8.0);
            widgets::section_label(ui, palette, "Configuration issues");
            for issue in view.issues {
                ui.add(
                    Label::new(
                        RichText::new(format!("- {}: {}", issue.feature_id, issue.message))
                            .size(12.0)
                            .color(palette.text),
                    )
                    .wrap(),
                );
            }
        }

        ui.add_space(10.0);
        path_row(
            ui,
            palette,
            "Configuration file",
            &view.paths.config_file().display().to_string(),
        );
        path_row(
            ui,
            palette,
            "Last valid backup",
            &view.paths.backup_file().display().to_string(),
        );
        path_row(
            ui,
            palette,
            "Recovery journal",
            &view.paths.recovery_journal_file().display().to_string(),
        );
        path_row(
            ui,
            palette,
            "Diagnostic logs",
            &view.paths.log_dir().display().to_string(),
        );
    });
}

fn active_features_card(ui: &mut Ui, palette: Palette, view: &UiView<'_>) {
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("Feature runtime state")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(4.0);
        let mut any = false;
        for entry in view.registry.iter() {
            let feature_state = entry.state();
            if !feature_state.is_enabled() && !feature_state.is_error() {
                continue;
            }
            any = true;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(entry.metadata().name.as_str())
                        .size(12.0)
                        .strong()
                        .color(palette.text),
                );
                ui.label(
                    RichText::new(feature_state.label())
                        .size(12.0)
                        .color(palette.secondary),
                );
                if let Some(message) = feature_state.error_message() {
                    ui.label(
                        RichText::new(message)
                            .size(12.0)
                            .color(palette.danger),
                    );
                }
            });
        }
        if !any {
            ui.add(
                Label::new(
                    RichText::new(
                        "No features are currently enabled or waiting for recovery. Enabled features are restored automatically when Omnimizo exits.",
                    )
                    .size(12.0)
                    .color(palette.secondary),
                )
                .wrap(),
            );
        }
    });
}
