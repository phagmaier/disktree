use disktree::{APP_ID, app::App, motion::Motion, scan::Scan, window_options};

fn main() -> eframe::Result {
    eframe::run_native(
        APP_ID,
        window_options(),
        Box::new(|creation| {
            let app = App::scanning(&creation.egui_ctx, Scan::installed);
            Ok(Box::new(app.with_motion(Motion::of_desktop())))
        }),
    )
}
