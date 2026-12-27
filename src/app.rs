//! Minimal application window for the foundation milestone.

use eframe::egui;

/// Root application state.
pub struct OmnimizoApp;

impl OmnimizoApp {
    /// Create the application and apply the base theme.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
        Self
    }
}

impl eframe::App for OmnimizoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(24.0);
            ui.heading("Omnimizo");
            ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
            ui.label("Native Windows 11 taskbar and shell customization");
        });
    }
}

/// Launch the Omnimizo desktop window.
pub fn run() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("Omnimizo")
            .with_inner_size([1080.0, 700.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Omnimizo",
        options,
        Box::new(|cc| Ok(Box::new(OmnimizoApp::new(cc)))),
    )
}
