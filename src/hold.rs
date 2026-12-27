use eframe::egui::{
    CursorIcon, Event, Id, Key, Painter, PointerButton, Rect, Response, Role, Sense, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, vec2,
};

use crate::{
    text::{self, TextStyle},
    theme::{self, ON_HOLD},
};

const SECONDS: f64 = 1.5;
const LONGEST_STEP: f64 = 0.1;
const PADDING: Vec2 = vec2(22.0, 13.0);
const LINE_HEIGHT: f32 = 19.6;
const LABEL: TextStyle = TextStyle::new(14.0, 700.0);

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Pointer,
    Space,
}

#[derive(Clone, Copy)]
struct Hold {
    source: Source,
    seconds: f64,
    seen: f64,
}

pub struct HoldButton {
    label: String,
    is_reversible: bool,
    hold: Option<Hold>,
}

impl HoldButton {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            is_reversible: false,
            hold: None,
        }
    }

    pub fn reversible(self) -> Self {
        Self {
            is_reversible: true,
            ..self
        }
    }

    pub fn relabel(&mut self, label: String) {
        if label != self.label {
            self.label = label;
            self.hold = None;
        }
    }

    pub fn size(&self, painter: &Painter) -> Vec2 {
        let label = text::measure(painter, &self.label, LABEL);
        vec2(label.size().x, LINE_HEIGHT) + PADDING * 2.0
    }

    pub fn show(&mut self, ui: &Ui, area: Rect, is_enabled: bool) -> bool {
        let sense = if is_enabled {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let response = ui.interact(area, Id::unique(("hold", &self.label)), sense);
        response.widget_info(|| {
            let label = format!("{}, for a second and a half", self.label);
            WidgetInfo::labeled(Role::Button, is_enabled, label)
        });
        let is_confirmed = is_enabled && self.advance(ui, &response);
        if !is_enabled || is_confirmed {
            self.hold = None;
        }
        if self.hold.is_some() {
            ui.ctx().request_repaint();
        }
        if is_enabled && response.gained_focus() {
            response.scroll_to_me(None);
        }
        self.paint(ui, &response, area, is_enabled);
        is_confirmed
    }

    fn advance(&mut self, ui: &Ui, response: &Response) -> bool {
        let now = ui.input(|input| input.time);
        self.hold = self
            .hold
            .filter(|hold| is_still_held(ui, response, hold.source))
            .map(|hold| Hold {
                seconds: hold.seconds + (now - hold.seen).clamp(0.0, LONGEST_STEP),
                seen: now,
                ..hold
            });
        if self.hold.is_none() {
            self.hold = pressed(ui, response).map(|source| Hold {
                source,
                seconds: 0.0,
                seen: now,
            });
        }
        self.hold.is_some_and(|hold| hold.seconds >= SECONDS)
    }

    fn paint(&self, ui: &Ui, response: &Response, area: Rect, is_enabled: bool) {
        let palette = theme::palette(ui.ctx());
        let painter = ui.painter();
        let label = text::measure(painter, &self.label, LABEL);
        let baseline = LABEL.baseline_in_line(area.top() + PADDING.y, LINE_HEIGHT);
        let left = area.left() + PADDING.x;
        if !is_enabled {
            painter.rect_filled(area, 0.0, palette.surface);
            text::draw(painter, left, baseline, label, palette.mid);
            return;
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let share = self.hold.map_or(0.0, |hold| hold.seconds / SECONDS) as f32;
        let (resting, held, on_resting, on_held) = if self.is_reversible {
            (palette.line, palette.ink, palette.ink, palette.background)
        } else {
            (palette.hold, palette.red, ON_HOLD, palette.on_red)
        };
        painter.rect_filled(area, 0.0, resting);
        let filled = area.with_max_x(area.left() + area.width() * share);
        painter.rect_filled(filled, 0.0, held);
        for (part, color) in [
            (filled, on_held),
            (area.with_min_x(filled.right()), on_resting),
        ] {
            let part = painter.with_clip_rect(part.intersect(painter.clip_rect()));
            text::draw(&part, left, baseline, label.clone(), color);
        }
        if response.has_focus() {
            painter.rect_stroke(area, 0.0, Stroke::new(2.0, palette.ink), StrokeKind::Inside);
            let inner = Stroke::new(1.0, palette.background);
            painter.rect_stroke(area.shrink(2.0), 0.0, inner, StrokeKind::Inside);
        }
    }
}

fn is_still_held(ui: &Ui, response: &Response, source: Source) -> bool {
    let is_window_focused = ui.input(|input| {
        let has_left = |event: &Event| matches!(event, Event::WindowFocused(false));
        input.focused && !input.events.iter().any(has_left)
    });
    let is_held = match source {
        Source::Pointer => {
            response.contains_pointer()
                && response.is_pointer_button_down_on()
                && ui.input(|input| {
                    let interrupts = |event: &Event| match event {
                        Event::PointerMoved(position) => {
                            !response.interact_rect.contains(*position)
                        }
                        Event::PointerButton { pressed, .. } => !pressed,
                        Event::PointerGone => true,
                        _ => false,
                    };
                    input.pointer.primary_down() && !input.events.iter().any(interrupts)
                })
        }
        Source::Space => {
            response.has_focus()
                && ui.input(|input| input.key_down(Key::Space) && !input.key_released(Key::Space))
        }
    };
    is_window_focused && is_held
}

fn pressed(ui: &Ui, response: &Response) -> Option<Source> {
    let (by_pointer, by_space) = ui.input(|input| {
        let by_pointer = input.events.iter().any(|event| {
            matches!(event, Event::PointerButton { button: PointerButton::Primary, pressed: true, pos, .. }
                if response.interact_rect.contains(*pos))
        });
        let by_space = input.events.iter().any(|event| {
            matches!(
                event,
                Event::Key {
                    key: Key::Space,
                    pressed: true,
                    repeat: false,
                    ..
                }
            )
        });
        (by_pointer, by_space)
    });
    [(by_pointer, Source::Pointer), (by_space, Source::Space)]
        .into_iter()
        .find(|&(is_pressed, source)| is_pressed && is_still_held(ui, response, source))
        .map(|(_, source)| source)
}
