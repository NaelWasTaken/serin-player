#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod history;
mod mpv_ipc;
mod playlist;

use app::SerinApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1080.0, 680.0])
            .with_min_inner_size([760.0, 500.0])
            .with_title("Serin Player — Batch Series Player"),
        ..Default::default()
    };

    eframe::run_native(
        "Serin Player",
        options,
        Box::new(|cc| Ok(Box::new(SerinApp::new(cc)))),
    )
}
