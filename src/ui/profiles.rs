//! Saved feature-set profiles: capture the current state under a name, apply, or delete.

use eframe::egui::{self, CornerRadius, Frame, Label, Margin, RichText, Stroke, Ui};

use super::widgets;
use super::{Action, UiState, UiView};
use crate::theme::Palette;

pub(super) fn show(
    ui: &mut Ui,
    palette: Palette,
    state: &mut UiState,
    _view: &UiView<'_>,
) -> Option<Action> {
    let mut action = None;
    widgets::page_heading(
        ui,
        palette,
        "Profiles",
        "Save the current feature selection and settings under a name, then switch between snapshots.",
    );
    save_card(ui, palette, state, &mut action);
    ui.add_space(14.0);
    list_card(ui, palette, state, view, &mut action);
    action
}

fn save_card(ui: &mut Ui, palette: Palette, state: &mut UiState, action: &mut Option<Action>) {
    widgets::section_label(ui, palette, "Save current state");
    ui.add_space(4.0);
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(
            RichText::new("New profile")
                .size(14.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(2.0);
        ui.add(
            Label::new(
                RichText::new(
                    "Captures every catalog feature's current on/off state and settings. Saving with an existing name replaces that profile. Names accept letters, digits, spaces, '-' and '_', up to 40 characters.",
                )
                .size(12.0)
                .color(palette.secondary),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.profile_name)
                    .desired_width(260.0)
                    .hint_text("e.g. Focus or Presentation")
                    .frame(input_frame(palette)),
            );
            if widgets::primary_button(ui, palette, "Save profile").clicked() {
                *action = Some(Action::SaveProfile {
                    name: state.profile_name.trim().to_owned(),
                });
            }
        });
    });
}

fn list_card(
    ui: &mut Ui,
    palette: Palette,
    state: &UiState,
    view: &UiView<'_>,
    action: &mut Option<Action>,
) {
    let profiles: Vec<(String, usize, usize, bool)> = state
        .config
        .profiles
        .iter()
        .map(|(name, profile)| {
            let enabled = profile
                .features
                .values()
                .filter(|feature| feature.enabled)
                .count();
            let active = state.config.active_profile.as_deref() == Some(name.as_str());
            (name.clone(), enabled, profile.features.len(), active)
        })
        .collect();

    widgets::section_label(ui, palette, "Saved profiles");
    ui.add_space(4.0);
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.add(
            Label::new(
                RichText::new(
                    "Applying a profile first restores every currently enabled feature, then applies the saved states and settings. Unsupported entries stay off and are reported.",
                )
                .size(12.0)
                .color(palette.secondary),
            )
            .wrap(),
        );
        if view.safe_mode.is_some() {
            ui.add_space(4.0);
            ui.add(
                Label::new(
                    RichText::new(
                        "Applying profiles is locked while safe mode is active. Leave safe mode first.",
                    )
                    .size(12.0)
                    .color(palette.warning),
                )
                .wrap(),
            );
        }
        ui.add_space(8.0);
        if profiles.is_empty() {
            ui.add(
                Label::new(
                    RichText::new(
                        "No profiles saved yet. Configure features, return here, and save the current state under a name.",
                    )
                    .size(12.0)
                    .color(palette.secondary),
                )
                .wrap(),
            );
            return;
        }

        for (index, (name, enabled, total, active)) in profiles.into_iter().enumerate() {
            if index > 0 {
                ui.add_space(8.0);
            }
            Frame::new()
                .fill(palette.elevated)
                .stroke(Stroke::new(1.0, palette.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(name.as_str())
                                .size(14.0)
                                .strong()
                                .color(palette.text),
                        );
                        if active {
                            widgets::pill(
                                ui,
                                "Last applied",
                                palette.accent,
                                widgets::with_alpha(palette.accent, 32),
                            );
                        }
                        ui.label(
                            RichText::new(format!("{enabled} enabled / {total} saved"))
                                .size(12.0)
                                .color(palette.secondary),
                        );
                        let apply = widgets::small_button(ui, palette, "Apply", false);
                        let apply = if view.safe_mode.is_some() {
                            apply.on_hover_text("Locked while safe mode is active.")
                        } else {
                            apply
                        };
                        if apply.clicked() && view.safe_mode.is_none() {
                            *action = Some(Action::ApplyProfile { name: name.clone() });
                        }
                        if widgets::small_button(ui, palette, "Delete", false).clicked() {
                            *action = Some(Action::DeleteProfile { name: name.clone() });
                        }
                    });
                });
        }
    });
}

fn input_frame(palette: Palette) -> Frame {
    Frame::new()
        .fill(palette.elevated)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(10, 8))
}
