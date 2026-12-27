use std::{env, process::Command, time::Instant};

use disktree::{
    APP_ID,
    app::App,
    nix::Installed,
    scan::{Scan, Store},
    window_options,
};
use eframe::egui::{Ui, ViewportCommand};

struct Launch {
    app: App,
    launched: Instant,
    first_frame: bool,
    map_drawn: bool,
    reported: bool,
}

impl Launch {
    fn report(&self, event: &str) {
        let elapsed = self.launched.elapsed().as_secs_f32();
        println!("{elapsed:.3} s  {event}");
    }
}

impl eframe::App for Launch {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if self.map_drawn {
            if !std::mem::replace(&mut self.reported, true) {
                self.report("saved map on screen");
            }
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        self.app.ui(ui, frame);
        if !std::mem::replace(&mut self.first_frame, true) {
            self.report("first frame drawn");
        }
        self.map_drawn = self.app.shows_saved_scan();
        ui.ctx().request_repaint();
    }
}

fn main() -> eframe::Result {
    let launched = Instant::now();
    let scanner = env::args().nth(1).expect("usage: launch_time SCANNER");
    eframe::run_native(
        APP_ID,
        window_options(),
        Box::new(move |creation| {
            let app = App::scanning(&creation.egui_ctx, move |previous, notify| {
                Scan::start(
                    Command::new(&scanner),
                    Store::of_user(),
                    Installed::read,
                    previous,
                    notify,
                )
            });
            Ok(Box::new(Launch {
                app,
                launched,
                first_frame: false,
                map_drawn: false,
                reported: false,
            }))
        }),
    )
}
