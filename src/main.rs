#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agents;
mod app;
mod backup;
mod core;
mod rules;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1080.0, 720.0])
        .with_title("SkillManager · Agent Skills & Rules Hub");
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "SkillManager · Agent Skills & Rules Hub",
        options,
        Box::new(|cc| Ok(Box::new(app::SkillManagerApp::new(cc)))),
    )
}
