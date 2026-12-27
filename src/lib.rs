pub mod app;
mod button;
pub mod changes;
mod cleaner;
pub mod cleanup;
mod cleanup_list;
mod findings;
mod format;
pub mod hold;
mod kinds;
pub mod layout;
mod map;
pub mod motion;
pub mod nix;
mod panel;
mod path_bar;
pub mod reclaim;
mod review;
pub mod sample;
pub mod scan;
mod stripes;
mod tabs;
mod text;
pub mod theme;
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
