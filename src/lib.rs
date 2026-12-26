pub mod app;
mod format;
pub mod layout;
mod map;
pub mod sample;
mod stripes;
mod text;
mod theme;
mod transition;
pub mod tree;

use eframe::{NativeOptions, egui::ViewportBuilder};

pub const APP_ID: &str = "disktree";

pub fn window_options() -> NativeOptions {
    NativeOptions {
        viewport: ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_title(APP_ID)
            .with_inner_size([1440.0, 900.0]),
        ..Default::default()
    }
}
