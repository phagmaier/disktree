use disktree::hold::HoldButton;
use eframe::egui::{
    CentralPanel, Color32, Context, Event, Id, Key, Modifiers, PointerButton, Pos2, RawInput, Rect,
    Sense, Shape, pos2, vec2,
};

const RED: Color32 = Color32::from_rgb(0xff, 0x4a, 0x3d);
const REVERSIBLE_HELD: Color32 = Color32::from_rgb(0xe8, 0xe6, 0xe1);
const FRAME: f64 = 0.05;
const TOO_SHORT: f64 = 1.45;
const LONG_ENOUGH: f64 = 1.55;
const WINDOW: Rect = Rect::from_min_max(Pos2::ZERO, pos2(400.0, 200.0));
const BUTTON: Rect = Rect::from_min_max(pos2(20.0, 20.0), pos2(220.0, 60.0));
const NEIGHBOUR: Rect = Rect::from_min_max(pos2(20.0, 100.0), pos2(220.0, 140.0));

struct Session {
    ctx: Context,
    button: HoldButton,
    time: f64,
    is_enabled: bool,
    is_window_focused: bool,
    held_key: Option<Key>,
    confirmed: usize,
    fills: Vec<(Color32, Rect)>,
}

impl Session {
    fn open() -> Self {
        let mut session = Self {
            ctx: Context::default(),
            button: HoldButton::new("Hold to move 1 item to trash"),
            time: 0.0,
            is_enabled: true,
            is_window_focused: true,
            held_key: None,
            confirmed: 0,
            fills: Vec::new(),
        };
        session.wait(2.0 * FRAME);
        session
    }

    fn with_button_focused() -> Self {
        let mut session = Self::open();
        session.press(Key::Tab);
        session.release(Key::Tab);
        session
    }

    fn send_after(&mut self, seconds: f64, events: Vec<Event>) {
        self.time += seconds;
        let input = RawInput {
            screen_rect: Some(WINDOW),
            time: Some(self.time),
            focused: self.is_window_focused,
            events,
            ..Default::default()
        };
        let mut is_confirmed = false;
        let output = self.ctx.run_ui(input, |ui| {
            CentralPanel::default().show(ui, |ui| {
                is_confirmed |= self.button.show(ui, BUTTON, self.is_enabled);
                ui.interact(NEIGHBOUR, Id::unique("neighbour"), Sense::click());
            });
        });
        self.fills = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(rect) => Some((rect.fill, rect.rect)),
                _ => None,
            })
            .collect();
        output.drop_without_applying_deltas();
        self.confirmed += usize::from(is_confirmed);
    }

    fn filled(&self, color: Color32) -> f32 {
        let fills = self.fills.iter().filter(|(fill, _)| *fill == color);
        fills.map(|(_, area)| area.width()).sum()
    }

    fn send(&mut self, event: Event) {
        self.send_after(FRAME, vec![event]);
    }

    fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME).round() as usize {
            let repeat = self.held_key.map(|key| key_event(key, true));
            self.send_after(FRAME, repeat.into_iter().collect());
        }
    }

    fn point_at(&mut self, area: Rect) {
        self.send(Event::PointerMoved(area.center()));
    }

    fn press_pointer(&mut self, area: Rect) {
        self.point_at(area);
        self.send(pointer_event(area, true));
    }

    fn release_pointer(&mut self, area: Rect) {
        self.send(pointer_event(area, false));
    }

    fn press(&mut self, key: Key) {
        self.held_key = Some(key);
        self.send(key_event(key, true));
    }

    fn release(&mut self, key: Key) {
        self.held_key = None;
        self.send(key_event(key, false));
    }

    fn focus_window(&mut self, is_focused: bool) {
        self.is_window_focused = is_focused;
        self.send(Event::WindowFocused(is_focused));
    }

    fn assert_a_full_hold_still_works(&mut self) {
        let before = self.confirmed;
        self.press_pointer(BUTTON);
        self.wait(LONG_ENOUGH);
        self.release_pointer(BUTTON);
        assert_eq!(self.confirmed, before + 1);
    }
}

fn pointer_event(area: Rect, pressed: bool) -> Event {
    Event::PointerButton {
        pos: area.center() + vec2(1.0, 0.0),
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn key_event(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn holding_the_pointer_for_a_second_and_a_half_confirms_once() {
    let mut session = Session::open();
    session.press_pointer(BUTTON);
    session.wait(TOO_SHORT);
    assert_eq!(session.confirmed, 0);
    session.wait(LONG_ENOUGH - TOO_SHORT);
    assert_eq!(session.confirmed, 1);
    session.wait(5.0);
    assert_eq!(session.confirmed, 1);
}

#[test]
fn holding_space_for_a_second_and_a_half_confirms_once() {
    let mut session = Session::with_button_focused();
    session.press(Key::Space);
    session.wait(TOO_SHORT);
    assert_eq!(session.confirmed, 0);
    session.wait(LONG_ENOUGH - TOO_SHORT);
    assert_eq!(session.confirmed, 1);
    session.wait(5.0);
    assert_eq!(session.confirmed, 1);
}

#[test]
fn clicking_or_tapping_space_does_nothing_however_often() {
    let mut session = Session::with_button_focused();
    for _ in 0..40 {
        session.press_pointer(BUTTON);
        session.release_pointer(BUTTON);
        session.press(Key::Space);
        session.release(Key::Space);
    }
    assert_eq!(session.confirmed, 0);
    session.assert_a_full_hold_still_works();
}

#[test]
fn letting_go_early_starts_the_next_hold_from_zero() {
    let mut session = Session::with_button_focused();
    for _ in 0..2 {
        session.press_pointer(BUTTON);
        session.wait(TOO_SHORT);
        session.release_pointer(BUTTON);
        session.press(Key::Space);
        session.wait(TOO_SHORT);
        session.release(Key::Space);
    }
    assert_eq!(session.confirmed, 0);
    session.assert_a_full_hold_still_works();
}

#[test]
fn enter_does_nothing_even_when_held() {
    let mut session = Session::with_button_focused();
    session.press(Key::Enter);
    session.wait(5.0);
    session.release(Key::Enter);
    assert_eq!(session.confirmed, 0);
    session.assert_a_full_hold_still_works();
}

#[test]
fn leaving_the_button_cancels_and_coming_back_does_not_resume() {
    let mut session = Session::open();
    session.press_pointer(BUTTON);
    session.wait(1.0);
    session.point_at(NEIGHBOUR);
    session.point_at(BUTTON);
    session.wait(5.0);
    session.release_pointer(BUTTON);
    assert_eq!(session.confirmed, 0);
    session.assert_a_full_hold_still_works();
}

#[test]
fn moving_the_keyboard_focus_away_cancels() {
    let mut session = Session::with_button_focused();
    session.press(Key::Space);
    session.wait(1.0);
    session.send(key_event(Key::Tab, true));
    session.wait(5.0);
    session.release(Key::Space);
    assert_eq!(session.confirmed, 0);
    session.assert_a_full_hold_still_works();
}

#[test]
fn switching_to_another_window_cancels_and_coming_back_does_not_resume() {
    let mut session = Session::open();
    session.press_pointer(BUTTON);
    session.wait(1.0);
    session.focus_window(false);
    session.focus_window(true);
    session.wait(5.0);
    session.release_pointer(BUTTON);
    assert_eq!(session.confirmed, 0);

    session.assert_a_full_hold_still_works();
    session.press(Key::Space);
    session.wait(1.0);
    session.focus_window(false);
    session.wait(5.0);
    assert_eq!(session.confirmed, 1);
}

#[test]
fn a_press_that_began_elsewhere_does_not_count() {
    let mut session = Session::open();
    session.press_pointer(NEIGHBOUR);
    session.point_at(BUTTON);
    session.wait(5.0);
    session.release_pointer(BUTTON);
    assert_eq!(session.confirmed, 0);
    session.assert_a_full_hold_still_works();
}

#[test]
fn a_click_during_a_freeze_is_not_mistaken_for_a_hold() {
    let mut session = Session::with_button_focused();
    session.press_pointer(BUTTON);
    session.send_after(5.0, vec![pointer_event(BUTTON, false)]);
    session.press(Key::Space);
    session.held_key = None;
    session.send_after(5.0, vec![key_event(Key::Space, false)]);
    assert_eq!(session.confirmed, 0);
    session.assert_a_full_hold_still_works();
}

#[test]
fn a_button_switched_off_while_an_action_runs_needs_a_new_press_afterwards() {
    let mut session = Session::open();
    session.press_pointer(BUTTON);
    session.wait(1.0);
    session.is_enabled = false;
    session.wait(5.0);
    session.is_enabled = true;
    session.wait(5.0);
    session.release_pointer(BUTTON);
    assert_eq!(session.confirmed, 0);
    session.assert_a_full_hold_still_works();
}

#[test]
fn only_a_permanent_hold_is_red_and_both_show_progress_until_cancelled() {
    for is_reversible in [true, false] {
        let mut session = Session::open();
        if is_reversible {
            session.button = HoldButton::new("Hold to move 1 item to trash").reversible();
        }
        let (own, other) = if is_reversible {
            (REVERSIBLE_HELD, RED)
        } else {
            (RED, REVERSIBLE_HELD)
        };
        session.press_pointer(BUTTON);
        session.wait(0.75);
        let half = session.filled(own) / BUTTON.width();
        assert!((0.45..0.55).contains(&half), "{half}");
        assert_eq!(session.filled(other), 0.0);
        session.point_at(NEIGHBOUR);
        assert_eq!(session.filled(own), 0.0);
        session.wait(2.0);
        assert_eq!(session.confirmed, 0);
        session.release_pointer(NEIGHBOUR);
        session.assert_a_full_hold_still_works();
    }
}
