use disktree::{APP_ID, app::App, window_options};

fn main() -> eframe::Result {
    eframe::run_native(
        APP_ID,
        window_options(),
        Box::new(|creation| Ok(Box::new(App::new(&creation.egui_ctx)))),
    )
}
