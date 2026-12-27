use disktree::{
    APP_ID,
    app::App,
    cleanup::Home,
    motion::Motion,
    scan::{self, Scan},
    window_options,
};

fn main() -> eframe::Result {
    eframe::run_native(
        APP_ID,
        window_options(),
        Box::new(|creation| {
            let app = App::scanning(&creation.egui_ctx, Scan::installed);
            let app = app.with_motion(Motion::of_desktop());
            Ok(Box::new(app.acting_in(Home::at(scan::home()))))
        }),
    )
}
