use eframe::egui::{CursorIcon, Id, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2};

use crate::{
    text::{self, TextStyle},
    theme::{INK, LINE, MID, RED},
};

const PLACES: f32 = 4.0;
const LINE_HEIGHT: f32 = 19.6;
const LABEL: TextStyle = TextStyle::new(14.0, 600.0);
const TABS: [(Tab, &str); 4] = [
    (Tab::Largest, "Largest"),
    (Tab::Changed, "Changed"),
    (Tab::Reclaim, "Reclaim"),
    (Tab::Nix, "Nix"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    Largest,
    Changed,
    Reclaim,
    Nix,
}

pub fn show(ui: &Ui, current: Tab, area: Rect) -> Option<Tab> {
    let painter = ui.painter_at(area);
    let rule = area.with_min_y(area.bottom() - 1.0);
    painter.rect_filled(rule, 0.0, LINE);
    let width = area.width() / PLACES;
    let mut chosen = None;
    for (position, (tab, name)) in TABS.into_iter().enumerate() {
        let left = area.left() + width * position as f32;
        let button = Rect::from_min_max(pos2(left, area.top()), pos2(left + width, area.bottom()));
        let is_current = tab == current;
        let response = ui.interact(button, Id::unique(("tab", tab)), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Tab, true, is_current, name));
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if is_current {
            painter.rect_filled(button.with_min_y(button.bottom() - 2.0), 0.0, RED);
        }
        let color = if is_current || response.hovered() {
            INK
        } else {
            MID
        };
        let label = text::measure(&painter, name, LABEL);
        let line_top = button.center().y - 0.5 - LINE_HEIGHT / 2.0;
        let baseline = LABEL.baseline_in_line(line_top, LINE_HEIGHT);
        let left = button.center().x - label.size().x / 2.0;
        text::draw(&painter, left, baseline, label, color);
        if response.has_focus() {
            painter.rect_stroke(button, 0.0, Stroke::new(2.0, INK), StrokeKind::Inside);
        }
        if response.clicked() && !is_current {
            chosen = Some(tab);
        }
    }
    chosen
}
