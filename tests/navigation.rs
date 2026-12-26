use disktree::app::App;
use eframe::egui::{
    CentralPanel, Context, Event, Frame, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2,
    vec2,
};

const HOME: &str = "/home/phagmaier";
const PROJECTS_HEADER: Pos2 = pos2(850.0, 189.0);
const HADES_FILE: Pos2 = pos2(200.0, 400.0);
const WHOLE_DISK: Pos2 = pos2(60.0, 153.0);

struct Session {
    ctx: Context,
    app: App,
    time: f64,
}

impl Session {
    fn open() -> Self {
        let ctx = Context::default();
        let app = App::sample(&ctx);
        let mut session = Self {
            ctx,
            app,
            time: 0.0,
        };
        session.send(vec![]);
        session.send(vec![]);
        session
    }

    fn send(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let output = self.ctx.run_ui(input, |ui| {
            CentralPanel::default()
                .frame(Frame::NONE)
                .show(ui, |ui| app.draw(ui));
        });
        output.drop_without_applying_deltas();
    }

    fn click(&mut self, pos: Pos2) -> String {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.send(vec![Event::PointerMoved(pos)]);
        self.send(vec![button(true)]);
        self.send(vec![button(false)]);
        self.app.open_folder()
    }

    fn press(&mut self, key: Key) -> String {
        self.send(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        self.app.open_folder()
    }
}

#[test]
fn clicking_a_folder_opens_it_and_escape_or_backspace_goes_up() {
    let mut session = Session::open();
    assert_eq!(session.app.open_folder(), HOME);
    assert_eq!(session.click(PROJECTS_HEADER), "/home/phagmaier/Projects");
    assert_eq!(session.press(Key::Escape), HOME);
    assert_eq!(session.press(Key::Backspace), "/");
    assert_eq!(session.press(Key::Backspace), "/");
}

#[test]
fn clicking_a_file_stays_in_the_open_folder() {
    let mut session = Session::open();
    assert_eq!(session.click(HADES_FILE), HOME);
}

#[test]
fn the_path_bar_opens_a_parent_folder() {
    let mut session = Session::open();
    session.click(PROJECTS_HEADER);
    assert_eq!(session.click(WHOLE_DISK), "/");
}
