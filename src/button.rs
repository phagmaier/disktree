use eframe::egui::{
    CursorIcon, Id, Painter, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    vec2,
};

use crate::{
    text::{self, TextStyle},
    theme,
};

pub const HEIGHT: f32 = 35.6;
const PADDING: f32 = 13.0;
const LINE_HEIGHT: f32 = 19.6;
const LABEL: TextStyle = TextStyle::new(14.0, 600.0);

pub struct Button<'a> {
    pub id: Id,
    pub label: &'a str,
    pub spoken: &'a str,
    pub is_enabled: bool,
}

impl<'a> Button<'a> {
    pub fn new(id: Id, label: &'a str) -> Self {
        Self {
            id,
            label,
            spoken: label,
            is_enabled: true,
        }
    }

    pub fn size(&self, painter: &Painter) -> Vec2 {
        let label = text::measure(painter, self.label, LABEL);
        vec2(label.size().x + PADDING * 2.0, HEIGHT)
    }

    pub fn show(&self, ui: &Ui, position: Pos2) -> bool {
        let palette = theme::palette(ui.ctx());
        let area = Rect::from_min_size(position, self.size(ui.painter()));
        let sense = if self.is_enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = ui.interact(area, self.id, sense);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, self.is_enabled, self.spoken));
        if response.gained_focus() {
            response.scroll_to_me(None);
        }
        let painter = ui.painter();
        if self.is_enabled && response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            painter.rect_filled(area, 0.0, palette.hover);
        }
        let edge = if response.has_focus() {
            Stroke::new(2.0, palette.ink)
        } else {
            Stroke::new(1.0, palette.line)
        };
        painter.rect_stroke(area, 0.0, edge, StrokeKind::Inside);
        let top = area.center().y - LINE_HEIGHT / 2.0;
        let baseline = LABEL.baseline_in_line(top, LINE_HEIGHT);
        let label = text::measure(painter, self.label, LABEL);
        let color = if self.is_enabled {
            palette.ink
        } else {
            palette.mid
        };
        text::draw(painter, area.left() + PADDING, baseline, label, color);
        response.clicked()
    }
}
