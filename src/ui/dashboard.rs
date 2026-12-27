//! Dashboard, favorites, category listings, and responsive feature cards.

use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Ui};

use super::widgets;
use super::{Action, Page, UiState, UiView};
use crate::features::{Category, FeatureMetadata};
use crate::theme::Palette;

/// Extra line shown under a category heading.
pub(super) fn category_blurb(category: Category) -> &'static str {
    match category {
        Category::TaskbarAppearance => {
            "Transparent, blurred, floating, per-monitor, and dynamic looks for the real taskbar."
        }
        Category::TaskbarBehavior => {
            "Height, icon sizing, alignment, hover effects, and interaction tweaks."
        }
        Category::StartMenu => "Start button colour, icon, size, and Start menu surface options.",
        Category::FileExplorer => {
            "Folder sizes, human-readable units, context menus, and Explorer density."
        }
        Category::ShellNotifications => {
            "Notification banners, Quick Settings, Control Center, clock, and volume flyout."
        }
    }
}

pub(super) fn show_dashboard(
    ui: &mut Ui,
    palette: Palette,
    state: &mut UiState,
    view: &UiView<'_>,
) -> Option<Action> {
    hero(ui, palette, view);
    ui.add_space(14.0);

    if !state.search.trim().is_empty() {
        search_results(ui, palette, state, view);
        return None;
    }

    startup_notices(ui, palette, view);
    ui.add_space(6.0);
    category_section(ui, palette, state, view);
    ui.add_space(16.0);
    favorite_section(ui, palette, state, view);
    None
}

pub(super) fn show_favorites(
    ui: &mut Ui,
    palette: Palette,
    state: &mut UiState,
    view: &UiView<'_>,
) -> Option<Action> {
    let query = state.search.trim().to_lowercase();
    let ids: Vec<String> = state
        .config
        .ui
        .favorites
        .iter()
        .filter(|id| view.registry.get(id.as_str()).is_some())
        .filter(|id| {
            view.registry
                .get(id.as_str())
                .is_some_and(|entry| matches_query(entry.metadata(), &query))
        })
        .cloned()
        .collect();

    if ids.is_empty() {
        if query.is_empty() {
            empty_card(
                ui,
                palette,
                "No favorites yet",
                "Open any feature and choose Pin to keep it here for quick access.",
            );
            ui.add_space(10.0);
            if widgets::secondary_button(ui, palette, "Open dashboard").clicked() {
                state.page = Page::Dashboard;
            }
        } else {
            empty_card(
                ui,
                palette,
                "No favorites match your search",
                "Try a different search term or clear the search field.",
            );
        }
        return None;
    }

    ui.label(
        RichText::new(format!(
            "{} pinned feature{}",
            ids.len(),
            if ids.len() == 1 { "" } else { "s" }
        ))
        .size(13.0)
        .color(palette.secondary),
    );
    ui.add_space(10.0);
    feature_grid(ui, palette, state, view, &ids);
    None
}

pub(super) fn show_category(
    ui: &mut Ui,
    palette: Palette,
    state: &mut UiState,
    view: &UiView<'_>,
    category: Category,
) -> Option<Action> {
    if widgets::secondary_button(ui, palette, "Back to dashboard").clicked() {
        state.page = Page::Dashboard;
    }
    ui.add_space(10.0);
    ui.add(
        egui::Label::new(
            RichText::new(category_blurb(category))
                .size(14.0)
                .color(palette.secondary),
        )
        .wrap(),
    );
    ui.add_space(8.0);

    let total = view
        .registry
        .iter()
        .filter(|entry| entry.metadata().category == category)
        .count();
    let available = view
        .registry
        .iter()
        .filter(|entry| entry.metadata().category == category && entry.is_operational())
        .count();
    let enabled = view
        .registry
        .iter()
        .filter(|entry| entry.metadata().category == category && entry.state().is_enabled())
        .count();
    ui.horizontal_wrapped(|ui| {
        widgets::pill(
            ui,
            format!("{total} features"),
            palette.text,
            palette.elevated,
        );
        widgets::pill(
            ui,
            format!("{available} available"),
            palette.secondary,
            palette.elevated,
        );
        widgets::pill(
            ui,
            format!("{enabled} enabled"),
            palette.secondary,
            palette.elevated,
        );
    });
    ui.add_space(12.0);

    let query = state.search.trim().to_lowercase();
    let ids: Vec<String> = view
        .registry
        .iter()
        .filter(|entry| entry.metadata().category == category)
        .filter(|entry| matches_query(entry.metadata(), &query))
        .map(|entry| entry.metadata().id.as_str().to_owned())
        .collect();

    if ids.is_empty() {
        if query.is_empty() {
            empty_card(
                ui,
                palette,
                "No features in this category",
                "This category is currently empty in the catalog.",
            );
        } else {
            empty_card(
                ui,
                palette,
                "No features match your search",
                "Try a different search term or clear the search field.",
            );
        }
    } else {
        feature_grid(ui, palette, state, view, &ids);
    }
    None
}

fn hero(ui: &mut Ui, palette: Palette, view: &UiView<'_>) {
    widgets::card(palette, 20).show(ui, |ui| {
        let supported = view.compatibility.is_supported();
        ui.horizontal_wrapped(|ui| {
            widgets::pill(
                ui,
                "Native shell customization",
                palette.accent,
                widgets::with_alpha(palette.accent, 32),
            );
            let (fg, bg) = if supported {
                (
                    palette.success,
                    widgets::with_alpha(palette.success, 32),
                )
            } else {
                (
                    palette.danger,
                    widgets::with_alpha(palette.danger, 32),
                )
            };
            widgets::pill(ui, view.compatibility.tier.label(), fg, bg);
        });
        ui.add_space(8.0);
        ui.label(
            RichText::new("Make Windows 11 feel like yours.")
                .size(24.0)
                .strong()
                .color(palette.text),
        );
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Omnimizo customizes the real taskbar, Start menu, File Explorer, and shell components - never a replacement taskbar. Every feature shows its honest support level, and controls without a working backend stay disabled.",
                )
                .size(14.0)
                .color(palette.secondary),
            )
            .wrap(),
        );
        ui.add_space(14.0);
        stat_tiles(ui, palette, view);
    });
}

fn stat_tiles(ui: &mut Ui, palette: Palette, view: &UiView<'_>) {
    let tiles = [
        ("Available", view.registry.operational_count()),
        ("Enabled", view.registry.enabled_count()),
        ("In catalog", view.registry.len()),
        ("Unavailable", view.registry.unavailable_count()),
    ];
    let columns = if ui.available_width() >= 620.0 { 4 } else { 2 };

    for chunk in tiles.chunks(columns) {
        ui.columns(columns, |cols| {
            for (column, tile) in cols.iter_mut().zip(chunk.iter()) {
                Frame::new()
                    .fill(palette.elevated)
                    .stroke(Stroke::new(1.0, palette.border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(12))
                    .show(column, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new(tile.1.to_string())
                                .size(22.0)
                                .strong()
                                .color(palette.text),
                        );
                        ui.label(RichText::new(tile.0).size(11.0).color(palette.secondary));
                    });
            }
        });
        ui.add_space(8.0);
    }
}

fn startup_notices(ui: &mut Ui, palette: Palette, view: &UiView<'_>) {
    let mut items: Vec<String> = Vec::new();
    if let Some(message) = view.load_status.message() {
        items.push(message);
    }
    items.extend(view.warnings.iter().cloned());
    for issue in view.issues {
        items.push(format!("{}: {}", issue.feature_id, issue.message));
    }
    if items.is_empty() {
        return;
    }

    ui.add_space(8.0);
    widgets::card(palette, 14)
        .fill(widgets::with_alpha(palette.warning, 22))
        .stroke(Stroke::new(1.0, widgets::with_alpha(palette.warning, 95)))
        .show(ui, |ui| {
            ui.label(
                RichText::new("Startup notices")
                    .size(13.0)
                    .strong()
                    .color(palette.warning),
            );
            ui.add_space(2.0);
            for item in &items {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("- {item}"))
                            .size(12.0)
                            .color(palette.text),
                    )
                    .wrap(),
                );
            }
        });
    ui.add_space(8.0);
}

fn category_section(ui: &mut Ui, palette: Palette, state: &mut UiState, view: &UiView<'_>) {
    ui.label(
        RichText::new("Browse by category")
            .size(16.0)
            .strong()
            .color(palette.text),
    );
    ui.add_space(6.0);
    let columns = if ui.available_width() >= 620.0 { 2 } else { 1 };

    for chunk in Category::ALL.chunks(columns) {
        let chunk_columns = chunk.len();
        ui.columns(chunk_columns, |cols| {
            for (column, category) in cols.iter_mut().zip(chunk.iter().copied()) {
                let total = view
                    .registry
                    .iter()
                    .filter(|entry| entry.metadata().category == category)
                    .count();
                let available = view
                    .registry
                    .iter()
                    .filter(|entry| entry.metadata().category == category && entry.is_operational())
                    .count();

                widgets::card(palette, 16).show(column, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.set_min_height(102.0);
                    let title = ui
                        .add(
                            egui::Label::new(
                                RichText::new(category.label())
                                    .size(15.0)
                                    .strong()
                                    .color(palette.text),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if title.clicked() {
                        state.page = Page::Category(category);
                    }
                    ui.add_space(2.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(category_blurb(category))
                                .size(12.0)
                                .color(palette.secondary),
                        )
                        .wrap(),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{total} features · {available} available"))
                                .size(11.0)
                                .color(palette.secondary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::small_button(ui, palette, "Open", false).clicked() {
                                state.page = Page::Category(category);
                            }
                        });
                    });
                });
            }
        });
        ui.add_space(8.0);
    }
}

fn favorite_section(ui: &mut Ui, palette: Palette, state: &mut UiState, view: &UiView<'_>) {
    ui.label(
        RichText::new("Favorites")
            .size(16.0)
            .strong()
            .color(palette.text),
    );
    ui.add_space(6.0);
    let ids: Vec<String> = state
        .config
        .ui
        .favorites
        .iter()
        .filter(|id| view.registry.get(id.as_str()).is_some())
        .cloned()
        .collect();
    if ids.is_empty() {
        empty_card(
            ui,
            palette,
            "No favorites yet",
            "Open any feature and choose Pin to keep it here for quick access.",
        );
    } else {
        feature_grid(ui, palette, state, view, &ids);
    }
}

fn search_results(ui: &mut Ui, palette: Palette, state: &mut UiState, view: &UiView<'_>) {
    let query = state.search.trim().to_lowercase();
    let ids: Vec<String> = view
        .registry
        .iter()
        .filter(|entry| matches_query(entry.metadata(), &query))
        .map(|entry| entry.metadata().id.as_str().to_owned())
        .collect();

    if ids.is_empty() {
        empty_card(
            ui,
            palette,
            "No matching features",
            &format!(
                "Nothing in the catalog matches \"{}\".",
                state.search.trim()
            ),
        );
        ui.add_space(10.0);
        if widgets::secondary_button(ui, palette, "Clear search").clicked() {
            state.search.clear();
        }
        return;
    }

    ui.label(
        RichText::new(format!(
            "{} feature{} match \"{}\"",
            ids.len(),
            if ids.len() == 1 { "" } else { "s" },
            state.search.trim()
        ))
        .size(13.0)
        .color(palette.secondary),
    );
    ui.add_space(10.0);
    feature_grid(ui, palette, state, view, &ids);
}

fn matches_query(metadata: &FeatureMetadata, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    metadata.name.to_lowercase().contains(query)
        || metadata.description.to_lowercase().contains(query)
        || metadata.id.as_str().contains(query)
        || metadata.category.label().to_lowercase().contains(query)
}

fn feature_grid(
    ui: &mut Ui,
    palette: Palette,
    state: &mut UiState,
    view: &UiView<'_>,
    ids: &[String],
) {
    let columns = if ui.available_width() >= 840.0 {
        3
    } else if ui.available_width() >= 560.0 {
        2
    } else {
        1
    };

    for chunk in ids.chunks(columns) {
        ui.columns(columns, |cols| {
            for (column, id) in cols.iter_mut().zip(chunk.iter()) {
                feature_card(column, palette, state, view, id);
            }
        });
        ui.add_space(8.0);
    }
}

fn feature_card(ui: &mut Ui, palette: Palette, state: &mut UiState, view: &UiView<'_>, id: &str) {
    let Some(entry) = view.registry.get(id) else {
        return;
    };
    let metadata = entry.metadata().clone();
    let availability = metadata.availability.clone();
    let feature_state = entry.state().clone();
    let favorite = state.is_favorite(id);

    widgets::card(palette, 14).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.set_min_height(160.0);

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(metadata.category.label())
                    .size(11.0)
                    .strong()
                    .color(palette.secondary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pin_label = if favorite { "Unpin" } else { "Pin" };
                let pin = widgets::small_button(ui, palette, pin_label, favorite)
                    .on_hover_text("Pin this feature to Favorites");
                if pin.clicked() {
                    state.toggle_favorite(id);
                }
            });
        });
        ui.add_space(2.0);

        let title = ui
            .add(
                egui::Label::new(
                    RichText::new(metadata.name.as_str())
                        .size(16.0)
                        .strong()
                        .color(palette.text),
                )
                .sense(Sense::click()),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Open feature");
        if title.clicked() {
            state.page = Page::Feature(id.to_owned());
        }

        ui.add_space(2.0);
        ui.add(
            egui::Label::new(
                RichText::new(metadata.description.as_str())
                    .size(12.0)
                    .color(palette.secondary),
            )
            .wrap(),
        );
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            let (fg, bg) = widgets::availability_colors(palette, &availability);
            widgets::pill(ui, availability.badge_label(), fg, bg);
            let state_label = ui.label(
                RichText::new(feature_state.label())
                    .size(11.0)
                    .strong()
                    .color(widgets::state_color(palette, &feature_state)),
            );
            if let Some(message) = feature_state.error_message() {
                state_label.on_hover_text(message);
            }
        });
        ui.add_space(4.0);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::small_button(ui, palette, "Details", false).clicked() {
                state.page = Page::Feature(id.to_owned());
            }
            ui.label(
                RichText::new(metadata.id.as_str())
                    .size(10.0)
                    .monospace()
                    .color(palette.secondary),
            );
        });
    });
}

fn empty_card(ui: &mut Ui, palette: Palette, title: &str, body: &str) {
    widgets::card(palette, 18).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(title).size(15.0).strong().color(palette.text));
        ui.add_space(2.0);
        ui.add(egui::Label::new(RichText::new(body).size(13.0).color(palette.secondary)).wrap());
    });
}
