use std::sync::Arc;

use disktree::{
    APP_ID,
    app::App,
    cleanup::Home,
    motion::Motion,
    nix::ThisMachine,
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
            let app = app.acting_in(Home::at(scan::home()));
            Ok(Box::new(app.managing(Arc::new(ThisMachine::default()))))
        }),
    )
}
