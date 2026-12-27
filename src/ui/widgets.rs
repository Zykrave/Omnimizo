//! Reusable painted controls and small layout helpers shared by the pages.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Margin, Response, RichText, Sense, Stroke,
    StrokeKind, Ui,
};

use crate::features::{Availability, FeatureState};
use crate::theme::Palette;

/// Apply an alpha channel to an opaque colour.
pub fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// Background frame for a rounded card.
pub fn card(palette: Palette, margin: i8) -> egui::Frame {
    egui::Frame::new()
        .fill(palette.card)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(margin))
}

/// Small rounded label used for badges and status chips.
pub fn pill(ui: &mut Ui, text: impl Into<String>, fg: Color32, bg: Color32) {
    let text: String = text.into();
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).strong().color(fg));
        });
}

/// Foreground and background colours for an availability badge.
pub fn availability_colors(palette: Palette, availability: &Availability) -> (Color32, Color32) {
    match availability {
        Availability::Supported => (palette.success, with_alpha(palette.success, 36)),
        Availability::Experimental => (palette.warning, with_alpha(palette.warning, 36)),
        Availability::Unsupported(_) => (palette.secondary, palette.elevated),
    }
}

/// Colour used for a runtime state label.
pub fn state_color(palette: Palette, state: &FeatureState) -> Color32 {
    match state {
        FeatureState::Disabled => palette.secondary,
        FeatureState::Enabled => palette.success,
        FeatureState::Error { .. } => palette.danger,
    }
}

/// Painted on/off switch. When `enabled` is false the control is inert and dimmed.
pub fn toggle_switch(ui: &mut Ui, palette: Palette, on: bool, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(44.0, 24.0), sense);

    if ui.is_rect_visible(rect) {
        let dim = if enabled { 1.0 } else { 0.4 };
        let track = if on {
            palette.accent.gamma_multiply(dim)
        } else {
            palette.elevated.gamma_multiply(dim)
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(12),
            track,
            Stroke::new(1.0, palette.border.gamma_multiply(dim)),
            StrokeKind::Inside,
        );
        let knob_x = if on {
            rect.right() - 12.0
        } else {
            rect.left() + 12.0
        };
        let knob = if on {
            palette.on_accent.gamma_multiply(dim)
        } else {
            palette.secondary.gamma_multiply(dim)
        };
        painter.circle_filled(egui::pos2(knob_x, rect.center().y), 8.0, knob);
    }

    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Circular accent colour swatch. The selected swatch gets an outer ring.
pub fn accent_swatch(ui: &mut Ui, palette: Palette, rgb: [u8; 3], selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let centre = rect.center();
        if selected {
            painter.circle_filled(centre, 14.0, palette.text);
        } else if response.hovered() {
            painter.circle_stroke(centre, 13.0, Stroke::new(1.0, palette.border));
        }
        let fill = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        painter.circle_filled(centre, if selected { 11.0 } else { 12.0 }, fill);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Pill-styled sidebar navigation entry.
pub fn nav_item(
    ui: &mut Ui,
    palette: Palette,
    icon: &str,
    label: &str,
    selected: bool,
    badge: Option<usize>,
) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), Sense::click());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let background = if selected {
            with_alpha(palette.accent, 40)
        } else if response.hovered() {
            palette.elevated
        } else {
            Color32::TRANSPARENT
        };
        if background != Color32::TRANSPARENT {
            painter.rect_filled(rect, CornerRadius::same(9), background);
        }
        let fg = if selected {
            palette.accent
        } else if response.hovered() {
            palette.text
        } else {
            palette.secondary
        };
        painter.text(
            egui::pos2(rect.left() + 12.0, rect.center().y),
            Align2::LEFT_CENTER,
            icon,
            FontId::proportional(13.0),
            fg,
        );
        painter.text(
            egui::pos2(rect.left() + 38.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.0),
            fg,
        );
        if let Some(count) = badge {
            painter.text(
                egui::pos2(rect.right() - 10.0, rect.center().y),
                Align2::RIGHT_CENTER,
                count.to_string(),
                FontId::proportional(11.0),
                palette.secondary,
            );
        }
    }

    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Filled accent button.
pub fn primary_button(ui: &mut Ui, palette: Palette, label: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(label).strong().color(palette.on_accent))
            .fill(palette.accent)
            .stroke(Stroke::new(1.0, palette.accent))
            .corner_radius(CornerRadius::same(9))
            .min_size(egui::vec2(0.0, 32.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Elevated neutral button.
pub fn secondary_button(ui: &mut Ui, palette: Palette, label: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(palette.text))
            .fill(palette.elevated)
            .stroke(Stroke::new(1.0, palette.border))
            .corner_radius(CornerRadius::same(9))
            .min_size(egui::vec2(0.0, 32.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Small compact button used inside cards.
pub fn small_button(ui: &mut Ui, palette: Palette, label: &str, active: bool) -> Response {
    let fill = if active {
        with_alpha(palette.accent, 40)
    } else {
        palette.elevated
    };
    let fg = if active { palette.accent } else { palette.text };
    ui.add(
        egui::Button::new(RichText::new(label).size(12.0).color(fg))
            .fill(fill)
            .stroke(Stroke::new(1.0, palette.border))
            .corner_radius(CornerRadius::same(8))
            .min_size(egui::vec2(0.0, 26.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Styled single-line search field.
pub fn search_field(ui: &mut Ui, palette: Palette, search: &mut String, width: f32) -> Response {
    let frame = egui::Frame::new()
        .fill(palette.card)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(10, 8));
    ui.add(
        egui::TextEdit::singleline(search)
            .hint_text("Search features by name, description, or ID")
            .desired_width(width)
            .frame(frame),
    )
}

/// Main page title with a muted subtitle.
pub fn page_heading(ui: &mut Ui, palette: Palette, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).size(26.0).strong().color(palette.text));
    if !subtitle.is_empty() {
        ui.add_space(2.0);
        ui.label(RichText::new(subtitle).size(14.0).color(palette.secondary));
    }
    ui.add_space(10.0);
}

/// Small uppercase section label.
pub fn section_label(ui: &mut Ui, palette: Palette, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(11.0)
            .strong()
            .color(palette.secondary),
    );
}

/// A round compatibility indicator with label.
pub fn status_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.5, color);
}
