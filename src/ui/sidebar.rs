//! Left navigation sidebar with brand, sections, and status footer.

use eframe::egui::{
    self, Align2, CornerRadius, FontId, Frame, Margin, RichText, Sense, Stroke, Ui,
};

use super::widgets;
use super::{Action, Page, UiState, UiView};
use crate::features::Category;
use crate::theme::Palette;

pub(super) fn show(
    ui: &mut Ui,
    state: &mut UiState,
    view: &UiView<'_>,
    palette: Palette,
) -> Option<Action> {
    let mut action = None;

    egui::ScrollArea::vertical()
        .id_salt("omnimizo_sidebar_scroll")
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(14, 18))
                .show(ui, |ui| {
                    brand(ui, palette);
                    ui.add_space(18.0);

                    widgets::section_label(ui, palette, "Workspace");
                    ui.add_space(2.0);
                    if widgets::nav_item(
                        ui,
                        palette,
                        "D",
                        "Dashboard",
                        state.page == Page::Dashboard,
                        None,
                    )
                    .clicked()
                    {
                        state.page = Page::Dashboard;
                        state.search.clear();
                    }
                    let fav_count = state
                        .config
                        .ui
                        .favorites
                        .iter()
                        .filter(|id| view.registry.get(id.as_str()).is_some())
                        .count();
                    if widgets::nav_item(
                        ui,
                        palette,
                        "F",
                        "Favorites",
                        state.page == Page::Favorites,
                        Some(fav_count),
                    )
                    .clicked()
                    {
                        state.page = Page::Favorites;
                        state.search.clear();
                    }
                    let profile_count = state.config.profiles.len();
                    if widgets::nav_item(
                        ui,
                        palette,
                        "P",
                        "Profiles",
                        state.page == Page::Profiles,
                        Some(profile_count),
                    )
                    .clicked()
                    {
                        state.page = Page::Profiles;
                        state.search.clear();
                    }

                    ui.add_space(12.0);
                    widgets::section_label(ui, palette, "Features");
                    ui.add_space(2.0);
                    for category in Category::ALL {
                        let count = view
                            .registry
                            .iter()
                            .filter(|entry| entry.metadata().category == category)
                            .count();
                        let selected = state.page == Page::Category(category);
                        if widgets::nav_item(
                            ui,
                            palette,
                            category_icon(category),
                            category.label(),
                            selected,
                            Some(count),
                        )
                        .clicked()
                        {
                            state.page = Page::Category(category);
                            state.search.clear();
                        }
                    }

                    ui.add_space(12.0);
                    widgets::section_label(ui, palette, "Application");
                    ui.add_space(2.0);
                    if widgets::nav_item(
                        ui,
                        palette,
                        "G",
                        "Settings",
                        state.page == Page::Settings,
                        None,
                    )
                    .clicked()
                    {
                        state.page = Page::Settings;
                    }
                    if widgets::nav_item(
                        ui,
                        palette,
                        "I",
                        "System & diagnostics",
                        state.page == Page::Diagnostics,
                        None,
                    )
                    .clicked()
                    {
                        state.page = Page::Diagnostics;
                    }

                    ui.add_space(18.0);
                    if let Some(retry) = save_card(ui, state, palette) {
                        action = Some(retry);
                    }
                    ui.add_space(8.0);
                    compatibility_card(ui, state, view, palette);
                });
        });

    action
}

fn brand(ui: &mut Ui, palette: Palette) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(10), palette.accent);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "O",
            FontId::proportional(18.0),
            palette.on_accent,
        );
        ui.vertical(|ui| {
            ui.label(
                RichText::new("Omnimizo")
                    .size(18.0)
                    .strong()
                    .color(palette.text),
            );
            ui.label(
                RichText::new(format!("v{} · native shell", env!("CARGO_PKG_VERSION")))
                    .size(11.0)
                    .color(palette.secondary),
            );
        });
    });
}

fn category_icon(category: Category) -> &'static str {
    match category {
        Category::TaskbarAppearance => "A",
        Category::TaskbarBehavior => "B",
        Category::StartMenu => "S",
        Category::FileExplorer => "E",
        Category::ShellNotifications => "N",
    }
}

fn save_card(ui: &mut Ui, state: &mut UiState, palette: Palette) -> Option<Action> {
    let mut action = None;
    let (dot, title, detail) = if state.save_error.is_some() {
        (
            palette.danger,
            "Save failed",
            "Your changes could not be written.",
        )
    } else if state.dirty {
        (
            palette.warning,
            "Saving changes...",
            "Changes are written automatically.",
        )
    } else {
        (palette.success, "All changes saved", "Autosave is enabled.")
    };

    Frame::new()
        .fill(palette.card)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                widgets::status_dot(ui, dot);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).size(12.0).strong().color(palette.text));
                    ui.label(RichText::new(detail).size(11.0).color(palette.secondary));
                });
            });
            if state.save_error.is_some() {
                ui.add_space(4.0);
                if widgets::small_button(ui, palette, "Retry save", false).clicked() {
                    action = Some(Action::SaveNow);
                }
            }
        });

    action
}

fn compatibility_card(ui: &mut Ui, state: &mut UiState, view: &UiView<'_>, palette: Palette) {
    let supported = view.compatibility.is_supported();
    let dot = if supported {
        palette.success
    } else {
        palette.danger
    };

    Frame::new()
        .fill(palette.card)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            if view.safe_mode.is_some() {
                widgets::pill(
                    ui,
                    "Safe mode active",
                    palette.warning,
                    widgets::with_alpha(palette.warning, 32),
                );
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                widgets::status_dot(ui, dot);
                ui.label(
                    RichText::new(view.compatibility.tier.label())
                        .size(12.0)
                        .strong()
                        .color(palette.text),
                );
            });
            ui.label(
                RichText::new(view.compatibility.environment_label())
                    .size(11.0)
                    .color(palette.secondary),
            );
            ui.add_space(4.0);
            if widgets::small_button(ui, palette, "System details", false).clicked() {
                state.page = Page::Diagnostics;
            }
        });
}
