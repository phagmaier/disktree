use std::time::{Duration, Instant};

use eframe::egui::{
    CursorIcon, FontId, Frame, Id, Key, Modifiers, Rect, Role, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

use super::{BODY, BODY_STRONG, LINE_HEIGHT, write};
use crate::{
    button::Button,
    panel::style_scroll_bar,
    text::{self, TextStyle},
    theme,
    tree::{NodeId, Tree},
};

const ROW: f32 = 56.0;
const SLICE: Duration = Duration::from_millis(4);

#[derive(Default)]
pub(super) struct Search {
    query: String,
    needle: String,
    next: usize,
    matches: Vec<NodeId>,
    active: Option<usize>,
    offset: f32,
}

pub(super) enum SearchAction {
    Continue,
    Cancel,
    Reveal(NodeId),
}

impl Search {
    pub(super) fn restart(&mut self) {
        self.next = 1;
        self.matches.clear();
        self.active = None;
        self.offset = 0.0;
    }

    fn advance(&mut self, tree: &Tree) {
        let start = Instant::now();
        let mut folded = String::new();
        for node in tree.nodes_from(self.next) {
            let name = tree.title(node);
            if name.is_ascii() {
                folded.clear();
                folded.push_str(name);
                folded.make_ascii_lowercase();
            } else {
                folded = name.to_lowercase();
            }
            if folded.contains(&self.needle) && !tree.is_accounting(node) {
                self.matches.push(node);
            }
            self.next += 1;
            if self.next.is_multiple_of(512) && start.elapsed() >= SLICE {
                break;
            }
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, tree: &Tree) -> SearchAction {
        let palette = theme::palette(ui.ctx());
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) {
            return SearchAction::Cancel;
        }
        let up = pressed(Key::ArrowUp);
        let down = pressed(Key::ArrowDown);
        let enter = pressed(Key::Enter);
        let window = ui.max_rect().shrink(20.0);
        let width = window.width().min(760.0);
        let left = window.center().x - width / 2.0;
        let top = window.top() + (window.height() * 0.08).min(64.0);
        let title = TextStyle::new(26.0, 800.0);
        write(
            ui.painter(),
            left,
            title.baseline_in_line(top, 36.0),
            "Search this scan",
            title,
            palette.ink,
        );
        let cancel = Button::new(Id::unique("cancel search"), "Cancel");
        let x = left + width - cancel.size(ui.painter()).x;
        if cancel.show(ui, pos2(x, top)) {
            return SearchAction::Cancel;
        }
        let field = Rect::from_min_size(pos2(left, top + 52.0), vec2(width, 44.0));
        let id = Id::unique("search query");
        ui.memory_mut(|memory| memory.request_focus(id));
        ui.painter().rect_filled(field, 0.0, palette.surface);
        let edit = TextEdit::singleline(&mut self.query)
            .id(id)
            .font(FontId::proportional(17.0))
            .min_size(vec2(0.0, field.height()))
            .align(eframe::egui::Align2::LEFT_CENTER)
            .text_color(palette.ink)
            .frame(Frame::NONE)
            .desired_width(f32::INFINITY)
            .hint_text("File, folder or Nix package name");
        let response = ui.put(field.shrink2(vec2(12.0, 0.0)), edit);
        ui.painter().rect_stroke(
            field,
            0.0,
            Stroke::new(2.0, palette.ink),
            StrokeKind::Inside,
        );
        if response.changed() {
            self.restart();
            self.needle = self.query.to_lowercase();
            self.active = Some(0);
        }
        if self.needle.is_empty() {
            return SearchAction::Continue;
        }
        if self.next < tree.node_count() {
            self.advance(tree);
        }
        let searching = self.next < tree.node_count();
        if searching {
            ui.ctx().request_repaint();
        }
        let count = self.matches.len();
        let status = if searching {
            format!("Searching…  {count} found")
        } else {
            match count {
                0 => "No matches".to_owned(),
                1 => "1 match".to_owned(),
                _ => format!("{count} matches"),
            }
        };
        let baseline = BODY.baseline_in_line(field.bottom() + 12.0, LINE_HEIGHT);
        write(ui.painter(), left, baseline, &status, BODY, palette.mid);
        if count == 0 {
            return SearchAction::Continue;
        }
        let hint = if self.active.is_none() {
            "Scan changed. Choose a result again."
        } else {
            "Up / Down to select · Enter to reveal in Largest"
        };
        let hint = text::measure(ui.painter(), hint, BODY);
        let x = left + width - hint.size().x;
        if x > left + 180.0 {
            text::draw(ui.painter(), x, baseline, hint, palette.mid);
        }
        let area = Rect::from_min_max(
            pos2(left, field.bottom() + 44.0),
            pos2(left + width, window.bottom()),
        );
        if up || down {
            let index = match self.active {
                None => 0,
                Some(i) if up => i.saturating_sub(1),
                Some(i) => (i + 1).min(count - 1),
            };
            self.active = Some(index);
            let y = index as f32 * ROW;
            self.offset = self.offset.min(y).max(y + ROW - area.height());
        }
        if enter && let Some(index) = self.active {
            return SearchAction::Reveal(self.matches[index]);
        }
        let mut choice = SearchAction::Continue;
        ui.scope_builder(
            UiBuilder::new().max_rect(area).id_salt("search results"),
            |ui| {
                style_scroll_bar(ui);
                ui.spacing_mut().item_spacing.y = 0.0;
                let output = ScrollArea::vertical()
                    .auto_shrink(false)
                    .animated(false)
                    .vertical_scroll_offset(self.offset)
                    .show_rows(ui, ROW, count, |ui, rows| {
                        for index in rows {
                            let node = self.matches[index];
                            if result(ui, tree, node, self.active == Some(index)) {
                                choice = SearchAction::Reveal(node);
                            }
                        }
                    });
                self.offset = output.state.clamped_offset().y;
            },
        );
        choice
    }
}

fn result(ui: &mut Ui, tree: &Tree, node: NodeId, active: bool) -> bool {
    let palette = theme::palette(ui.ctx());
    let path = tree.path(node);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let response = ui
        .interact(area, Id::unique(("search result", &path)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, active, &path));
    let painter = ui.painter();
    if response.hovered() || active {
        painter.rect_filled(
            area,
            0.0,
            if response.hovered() {
                palette.hover
            } else {
                palette.surface
            },
        );
    }
    if active {
        let marker = area.shrink(4.0);
        painter.rect_filled(marker.with_max_x(marker.left() + 4.0), 0.0, palette.red);
    }
    let content = area.shrink2(vec2(16.0, 7.0));
    if let Some(name) = text::fit_name(painter, tree.title(node), BODY_STRONG, content.width()) {
        let baseline = BODY_STRONG.baseline_in_line(content.top(), LINE_HEIGHT);
        text::draw(painter, content.left(), baseline, name, palette.ink);
    }
    let mut is_path_whole = false;
    if let Some(label) = text::fit_end(painter, &path, BODY, content.width()) {
        is_path_whole = label.text() == path;
        let baseline = BODY.baseline_in_line(content.bottom() - LINE_HEIGHT, LINE_HEIGHT);
        text::draw(painter, content.left(), baseline, label, palette.mid);
    }
    if is_path_whole {
        response.clicked()
    } else {
        response.on_hover_text(path).clicked()
    }
}
