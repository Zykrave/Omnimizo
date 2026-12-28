//! Feature detail page: honest availability, switch, illustrative preview, settings.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Margin, RichText, Sense, Stroke, Ui,
};

use super::widgets;
use super::{Action, Page, UiState, UiView};
use crate::features::{Availability, FeatureState};
use crate::theme::Palette;

pub(super) fn show(
    ui: &mut Ui,
    palette: Palette,
    state: &mut UiState,
    view: &UiView<'_>,
    id: &str,
) -> Option<Action> {
    let Some(entry) = view.registry.get(id) else {
        widgets::card(palette, 18).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("Unknown feature")
                    .size(16.0)
                    .strong()
                    .color(palette.text),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "No feature with ID \"{id}\" exists in this build's catalog."
                    ))
                    .size(13.0)
                    .color(palette.secondary),
                )
                .wrap(),
            );
        });
        ui.add_space(10.0);
        if widgets::secondary_button(ui, palette, "Back to dashboard").clicked() {
            state.page = Page::Dashboard;
        }
        return None;
    };

    let metadata = entry.metadata().clone();
    let availability = metadata.availability.clone();
    let feature_state = entry.state().clone();
    let settings = entry.settings().clone();
    let presets = entry.presets().to_vec();
    let has_runtime = entry.has_runtime();
    let favorite = state.is_favorite(id);
    let safe_mode = view.safe_mode.is_some();
    let mut action: Option<Action> = None;

    if widgets::secondary_button(ui, palette, "Back").clicked() {
        state.page = Page::Category(metadata.category);
    }
    ui.add_space(10.0);

    header_card(
        ui,
        palette,
        state,
        id,
        &metadata,
        &availability,
        &feature_state,
        favorite,
    );
    ui.add_space(10.0);

    if matches!(&availability, Availability::Experimental) {
        widgets::card(palette, 14)
            .fill(widgets::with_alpha(palette.accent, 16))
            .stroke(Stroke::new(
                1.0,
                widgets::with_alpha(palette.accent, 85),
            ))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("Experimental backend")
                        .size(14.0)
                        .strong()
                        .color(palette.accent),
                );
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "This backend changes native Windows shell state through supported mechanisms that can behave differently between shell builds. Omnimizo captures the original state before applying, rolls back failed updates, and restores changes when the feature is disabled or Omnimizo exits.",
                        )
                        .size(13.0)
                        .color(palette.text),
                    )
                    .wrap(),
                );
            });
        ui.add_space(10.0);
    }

    if let Availability::Unsupported(reason) = &availability {
        widgets::card(palette, 14)
            .fill(widgets::with_alpha(palette.warning, 20))
            .stroke(Stroke::new(
                1.0,
                widgets::with_alpha(palette.warning, 100),
            ))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("Unavailable in this build")
                        .size(14.0)
                        .strong()
                        .color(palette.warning),
                );
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(reason.as_str()).size(13.0).color(palette.text),
                    )
                    .wrap(),
                );
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "The control below is disabled because there is no working backend. Nothing on your system is changed.",
                        )
                        .size(12.0)
                        .color(palette.secondary),
                    )
                    .wrap(),
                );
            });
        ui.add_space(10.0);
    }

    if let FeatureState::Error {
        message,
        desired_enabled,
    } = &feature_state
    {
        let note = if *desired_enabled {
            "Some Windows changes may still be applied. Use the switch to retry turning the feature off."
        } else {
            "Use the switch to try enabling the feature again."
        };
        widgets::card(palette, 14)
            .fill(widgets::with_alpha(palette.danger, 22))
            .stroke(Stroke::new(1.0, widgets::with_alpha(palette.danger, 105)))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("Last operation failed")
                        .size(14.0)
                        .strong()
                        .color(palette.danger),
                );
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(message.as_str())
                            .size(13.0)
                            .color(palette.text),
                    )
                    .wrap(),
                );
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(RichText::new(note).size(12.0).color(palette.secondary))
                        .wrap(),
                );
            });
        ui.add_space(10.0);
    }

    let can_toggle = availability.is_available() && has_runtime && !safe_mode;
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Enable feature")
                    .size(15.0)
                    .strong()
                    .color(palette.text),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let switch =
                    widgets::toggle_switch(ui, palette, feature_state.is_enabled(), can_toggle);
                if can_toggle {
                    if switch.clicked() {
                        action = Some(Action::ToggleFeature {
                            id: id.to_owned(),
                            enabled: !feature_state.is_enabled(),
                        });
                    }
                } else {
                    let reason = if safe_mode {
                        "Safe mode is active. Leave safe mode before changing features.".into()
                    } else {
                        match &availability {
                            Availability::Unsupported(reason) => reason.clone(),
                            Availability::Supported | Availability::Experimental => {
                                "No backend implementation is attached to this feature.".into()
                            }
                        }
                    };
                    switch.on_hover_text(format!("Disabled: {reason}"));
                }
            });
        });
        ui.add_space(2.0);
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Turn the native change on or off. Omnimizo restores the original Windows state when the feature is disabled and when the app exits.",
                )
                .size(12.0)
                .color(palette.secondary),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let (fg, bg) = widgets::availability_colors(palette, &availability);
            widgets::pill(ui, availability.badge_label(), fg, bg);
            ui.label(
                RichText::new(format!("State: {}", feature_state.label()))
                    .size(12.0)
                    .strong()
                    .color(widgets::state_color(palette, &feature_state)),
            );
        });
    });
    ui.add_space(10.0);

    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("Illustrative preview")
                .size(15.0)
                .strong()
                .color(palette.text),
        );
        ui.add(
            egui::Label::new(
                RichText::new(
                    "A visual mock of the intended look. It is not a live preview of your desktop and does not imply support.",
                )
                .size(12.0)
                .color(palette.secondary),
            )
            .wrap(),
        );
        ui.add_space(10.0);
        preview_mock(ui, palette);
    });
    ui.add_space(10.0);

    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("Feature settings")
                .size(15.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(4.0);
        if safe_mode {
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Feature settings are locked while safe mode is active. Leave safe mode to change presets or reset settings.",
                    )
                    .size(12.0)
                    .color(palette.warning),
                )
                .wrap(),
            );
            ui.add_space(4.0);
        }
        if has_runtime && availability.is_available() {
            let is_empty = settings
                .as_object()
                .is_none_or(|object| object.is_empty());
            if !presets.is_empty() {
                ui.label(
                    RichText::new("Presets")
                        .size(12.0)
                        .strong()
                        .color(palette.secondary),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for preset in &presets {
                        let response =
                            widgets::secondary_button(ui, palette, preset.label.as_str());
                        let response = if safe_mode {
                            response.on_hover_text("Locked while safe mode is active.")
                        } else {
                            response.on_hover_text(preset.description.as_str())
                        };
                        if response.clicked() && !safe_mode {
                            action = Some(Action::UpdateFeatureSettings {
                                id: id.to_owned(),
                                settings: preset.settings.clone(),
                            });
                        }
                    }
                });
                ui.add_space(8.0);
            }
            if is_empty {
                ui.add(
                    egui::Label::new(
                        RichText::new("This backend exposes no configurable settings yet.")
                            .size(13.0)
                            .color(palette.secondary),
                    )
                    .wrap(),
                );
            } else {
                let pretty = match serde_json::to_string_pretty(&settings) {
                    Ok(text) => text,
                    Err(_) => settings.to_string(),
                };
                egui::Frame::new()
                    .fill(palette.elevated)
                    .stroke(Stroke::new(1.0, palette.border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(pretty)
                                .size(11.0)
                                .monospace()
                                .color(palette.text),
                        );
                    });
                ui.add_space(8.0);
                let reset = widgets::secondary_button(ui, palette, "Reset to defaults");
                let reset = if safe_mode {
                    reset.on_hover_text("Locked while safe mode is active.")
                } else {
                    reset
                };
                if reset.clicked() && !safe_mode {
                    action = Some(Action::ResetFeatureSettings { id: id.to_owned() });
                }
            }
        } else if has_runtime {
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Settings are hidden because this feature is unavailable on this system.",
                    )
                    .size(13.0)
                    .color(palette.secondary),
                )
                .wrap(),
            );
        } else {
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "No settings are exposed because this build has no backend for this feature. Real controls will appear here only when a backend exists.",
                    )
                    .size(13.0)
                    .color(palette.secondary),
                )
                .wrap(),
            );
        }
    });
    ui.add_space(10.0);

    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("Technical details")
                .size(15.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(6.0);
        egui::Grid::new("feature_details")
            .num_columns(2)
            .spacing([18.0, 6.0])
            .show(ui, |ui| {
                detail_row(ui, palette, "Feature ID", metadata.id.as_str());
                detail_row(ui, palette, "Category", metadata.category.label());
                detail_row(ui, palette, "Availability", availability.badge_label());
                detail_row(ui, palette, "Restoration", metadata.restoration.label());
                detail_row(
                    ui,
                    palette,
                    "Backend attached",
                    if has_runtime { "Yes" } else { "No" },
                );
                detail_row(ui, palette, "Runtime state", feature_state.label());
                detail_row(
                    ui,
                    palette,
                    "Favorite",
                    if favorite { "Pinned" } else { "Not pinned" },
                );
            });
    });

    action
}

#[allow(clippy::too_many_arguments)]
fn header_card(
    ui: &mut Ui,
    palette: Palette,
    state: &mut UiState,
    id: &str,
    metadata: &crate::features::FeatureMetadata,
    availability: &Availability,
    feature_state: &FeatureState,
    favorite: bool,
) {
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            widgets::pill(
                ui,
                metadata.category.label(),
                palette.text,
                palette.elevated,
            );
            let (fg, bg) = widgets::availability_colors(palette, availability);
            widgets::pill(ui, availability.badge_label(), fg, bg);
            widgets::pill(
                ui,
                feature_state.label(),
                widgets::state_color(palette, feature_state),
                widgets::with_alpha(widgets::state_color(palette, feature_state), 32),
            );
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(metadata.name.as_str())
                    .size(22.0)
                    .strong()
                    .color(palette.text),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if favorite {
                    "Unpin"
                } else {
                    "Pin to favorites"
                };
                let pin = widgets::small_button(ui, palette, label, favorite)
                    .on_hover_text("Pin this feature to Favorites");
                if pin.clicked() {
                    state.toggle_favorite(id);
                }
            });
        });
        ui.label(
            RichText::new(metadata.id.as_str())
                .size(11.0)
                .monospace()
                .color(palette.secondary),
        );
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(metadata.description.as_str())
                    .size(14.0)
                    .color(palette.secondary),
            )
            .wrap(),
        );
    });
}

fn detail_row(ui: &mut Ui, palette: Palette, label: &str, value: &str) {
    ui.label(RichText::new(label).size(12.0).color(palette.secondary));
    ui.label(RichText::new(value).size(12.0).color(palette.text));
    ui.end_row();
}

fn preview_mock(ui: &mut Ui, palette: Palette) {
    let width = ui.available_width().clamp(240.0, 720.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 190.0), Sense::hover());
    response.on_hover_text("Illustrative mock only");

    let painter = ui.painter();
    let backdrop = if palette.is_dark {
        Color32::from_rgb(0x1B, 0x1D, 0x2A)
    } else {
        Color32::from_rgb(0xD8, 0xE2, 0xF2)
    };
    painter.rect(
        rect,
        CornerRadius::same(14),
        backdrop,
        Stroke::new(1.0, palette.border),
        egui::StrokeKind::Inside,
    );

    let blob_one = egui::pos2(
        rect.left() + rect.width() * 0.22,
        rect.top() + rect.height() * 0.30,
    );
    painter.circle_filled(
        blob_one,
        rect.height() * 0.32,
        widgets::with_alpha(palette.accent, 90),
    );
    let blob_two = egui::pos2(
        rect.left() + rect.width() * 0.74,
        rect.top() + rect.height() * 0.42,
    );
    painter.circle_filled(
        blob_two,
        rect.height() * 0.27,
        widgets::with_alpha(palette.success, 55),
    );

    let badge = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 12.0, rect.top() + 12.0),
        egui::vec2(92.0, 22.0),
    );
    painter.rect_filled(
        badge,
        CornerRadius::same(8),
        widgets::with_alpha(palette.card, 215),
    );
    painter.text(
        badge.center(),
        Align2::CENTER_CENTER,
        "Preview only",
        FontId::proportional(11.0),
        palette.text,
    );

    let window = egui::Rect::from_min_size(
        egui::pos2(rect.left() + rect.width() * 0.30, rect.top() + 44.0),
        egui::vec2(rect.width() * 0.42, 68.0),
    );
    painter.rect(
        window,
        CornerRadius::same(12),
        widgets::with_alpha(palette.card, if palette.is_dark { 230 } else { 245 }),
        Stroke::new(1.0, widgets::with_alpha(palette.border, 190)),
        egui::StrokeKind::Inside,
    );
    painter.rect_filled(
        egui::Rect::from_min_size(
            egui::pos2(window.left() + 12.0, window.top() + 12.0),
            egui::vec2(window.width() * 0.46, 8.0),
        ),
        CornerRadius::same(4),
        widgets::with_alpha(palette.text, 75),
    );
    painter.rect_filled(
        egui::Rect::from_min_size(
            egui::pos2(window.left() + 12.0, window.top() + 28.0),
            egui::vec2(window.width() * 0.72, 6.0),
        ),
        CornerRadius::same(3),
        widgets::with_alpha(palette.secondary, 90),
    );
    painter.rect_filled(
        egui::Rect::from_min_size(
            egui::pos2(window.left() + 12.0, window.top() + 42.0),
            egui::vec2(window.width() * 0.58, 6.0),
        ),
        CornerRadius::same(3),
        widgets::with_alpha(palette.secondary, 90),
    );

    let bar = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 16.0, rect.bottom() - 16.0 - 44.0),
        egui::pos2(rect.right() - 16.0, rect.bottom() - 16.0),
    );
    painter.rect(
        bar,
        CornerRadius::same(14),
        widgets::with_alpha(palette.card, if palette.is_dark { 235 } else { 248 }),
        Stroke::new(1.0, widgets::with_alpha(palette.accent, 150)),
        egui::StrokeKind::Inside,
    );
    painter.circle_filled(
        egui::pos2(bar.left() + 30.0, bar.center().y),
        11.0,
        palette.accent,
    );
    let icon_y = bar.center().y;
    let start_x = bar.left() + 56.0;
    for index in 0..4 {
        let centre = egui::pos2(start_x + index as f32 * 30.0 + 10.0, icon_y);
        painter.rect_filled(
            egui::Rect::from_center_size(centre, egui::vec2(20.0, 20.0)),
            CornerRadius::same(6),
            widgets::with_alpha(palette.text, if palette.is_dark { 38 } else { 28 }),
        );
    }
    painter.rect_filled(
        egui::Rect::from_center_size(
            egui::pos2(start_x + 40.0, bar.bottom() - 8.0),
            egui::vec2(12.0, 3.0),
        ),
        CornerRadius::same(2),
        palette.accent,
    );
    painter.text(
        egui::pos2(bar.right() - 16.0, bar.center().y),
        Align2::RIGHT_CENTER,
        "12:00",
        FontId::proportional(11.0),
        palette.text,
    );
}
