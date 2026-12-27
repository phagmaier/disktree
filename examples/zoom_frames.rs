use std::{
    env,
    process::Command,
    time::{Duration, Instant},
};

use disktree::{
    APP_ID,
    app::App,
    nix::Installed,
    scan::{Scan, Store},
    window_options,
};
use eframe::egui::{Ui, ViewportCommand};

const STOPS: [&str; 8] = [
    "/",
    "/home/phagmaier",
    "/home/phagmaier/.local/share",
    "/home/phagmaier/.local/share/Steam",
    "/home/phagmaier",
    "/home/phagmaier/Projects",
    "/",
    "/nix/store",
];
const WARM_UP: Duration = Duration::from_secs(2);
const PAUSE: Duration = Duration::from_millis(600);
const ZOOM: Duration = Duration::from_millis(420);
const ZOOMS: usize = 40;
const LATE_FRAME: Duration = Duration::from_millis(20);

struct Drive {
    app: App,
    scanned: bool,
    opened: Instant,
    zooms: usize,
    reported: bool,
    zoomed: Instant,
    previous: Option<Instant>,
    intervals: Vec<Duration>,
    work: Vec<Duration>,
    late: Vec<String>,
}

impl eframe::App for Drive {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let now = Instant::now();
        if self.scanned && !self.app.is_scanned() {
            self.opened = now;
        }
        if self.zooms > 0 && now - self.zoomed < ZOOM {
            if let Some(previous) = self.previous {
                let interval = now - previous;
                self.intervals.push(interval);
                if interval > LATE_FRAME {
                    let stop = STOPS[(self.zooms - 1) % STOPS.len()];
                    let into = now - self.zoomed;
                    let work = frame.info().cpu_usage.map(Duration::from_secs_f32);
                    self.late.push(format!(
                        "  {interval:.1?}, {into:.0?} into zoom {} to {stop}, work {work:.1?}",
                        self.zooms
                    ));
                }
            }
            if let Some(seconds) = frame.info().cpu_usage {
                self.work.push(Duration::from_secs_f32(seconds));
            }
        }
        self.previous = Some(now);

        let time = ui.input(|input| input.time);
        if now - self.opened > WARM_UP && now - self.zoomed > PAUSE {
            if self.zooms == ZOOMS {
                if !std::mem::replace(&mut self.reported, true) {
                    self.report(ui);
                }
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            self.app.zoom_to(STOPS[self.zooms % STOPS.len()], time);
            self.zooms += 1;
            self.zoomed = now;
        }
        self.app.ui(ui, frame);
        ui.ctx().request_repaint();
    }
}

impl Drive {
    fn report(&mut self, ui: &Ui) {
        self.intervals.sort();
        self.work.sort();
        let total: Duration = self.intervals.iter().sum();
        let rate = self.intervals.len() as f64 / total.as_secs_f64();
        println!("window {:?}", ui.max_rect().size());
        println!(
            "{ZOOMS} zooms, {} frames, {rate:.1} fps",
            self.intervals.len()
        );
        println!("late frames (over {LATE_FRAME:?}): {}", self.late.len());
        for late in &self.late {
            println!("{late}");
        }
        println!("interval {}", percentiles(&self.intervals));
        println!("processor time {}", percentiles(&self.work));
    }
}

fn percentiles(sorted: &[Duration]) -> String {
    let at = |share: f64| sorted[((sorted.len() - 1) as f64 * share) as usize];
    format!(
        "median {:.1?}, 95% {:.1?}, 99% {:.1?}, worst {:.1?}",
        at(0.5),
        at(0.95),
        at(0.99),
        at(1.0)
    )
}

fn main() -> eframe::Result {
    let mut options = window_options();
    options.viewport = options.viewport.with_fullscreen(true);
    eframe::run_native(
        APP_ID,
        options,
        Box::new(|creation| {
            let now = Instant::now();
            let ctx = &creation.egui_ctx;
            let scanner = env::args().nth(1);
            Ok(Box::new(Drive {
                scanned: scanner.is_some(),
                app: match scanner {
                    Some(program) => App::scanning(ctx, move |previous, notify| {
                        Scan::start(
                            Command::new(&program),
                            Store::of_user(),
                            Installed::read,
                            previous,
                            notify,
                        )
                    }),
                    None => App::sample(ctx),
                },
                opened: now,
                zooms: 0,
                reported: false,
                zoomed: now,
                previous: None,
                intervals: Vec::new(),
                work: Vec::new(),
                late: Vec::new(),
            }))
        }),
    )
}
