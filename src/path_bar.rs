use std::sync::Arc;

use eframe::egui::{
    Galley, Id, Painter, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
};

use crate::{
    text::{self, TextStyle},
    theme,
    tree::{NodeId, Tree},
};

pub fn height(narrow: bool) -> f32 {
    if narrow { 34.0 } else { 44.0 }
}

const LINE_HEIGHT: f32 = 19.6;
const PADDING: f32 = 7.0;
const SEPARATOR_MARGIN: f32 = 2.0;
const HIDDEN_FOLDERS: &str = "…";
const SEPARATOR: TextStyle = TextStyle::new(14.0, 400.0);
const PARENT: TextStyle = TextStyle::new(14.0, 500.0);
const CURRENT: TextStyle = TextStyle::new(14.0, 700.0);

struct Crumb<'a> {
    folder: NodeId,
    name: &'a str,
    label: Arc<Galley>,
}

impl Crumb<'_> {
    fn width(&self) -> f32 {
        self.label.size().x + PADDING * 2.0
    }
}

pub fn show(ui: &Ui, tree: &Tree, open: NodeId, bar: Rect) -> Option<NodeId> {
    let palette = theme::palette(ui.ctx());
    let painter = ui.painter_at(bar.expand2([PADDING, 0.0].into()));
    let top = bar.center().y - LINE_HEIGHT / 2.0;
    let baseline = PARENT.baseline_in_line(top, LINE_HEIGHT);
    let mut x = bar.left() - PADDING;
    let mut target = None;
    let crumbs = fitting_crumbs(&painter, tree, open, bar.right() - x);
    for (position, crumb) in crumbs.into_iter().enumerate() {
        if position > 0 {
            let separator = text::measure(&painter, "/", SEPARATOR);
            let width = separator.size().x;
            text::draw(
                &painter,
                x + SEPARATOR_MARGIN,
                baseline,
                separator,
                palette.mid,
            );
            x += width + SEPARATOR_MARGIN * 2.0;
        }
        let button = Rect::from_min_max(
            pos2(x, top - 4.0),
            pos2(x + crumb.width(), top + LINE_HEIGHT + 4.0),
        );
        let id = Id::unique(("path", tree.path(crumb.folder)));
        let response = ui.interact(button, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, crumb.name));
        let color = if crumb.folder == open || response.hovered() {
            palette.ink
        } else {
            palette.mid
        };
        text::draw(&painter, x + PADDING, baseline, crumb.label, color);
        if response.has_focus() {
            painter.rect_stroke(
                button,
                0.0,
                Stroke::new(2.0, palette.ink),
                StrokeKind::Inside,
            );
        }
        if response.clicked() {
            target = Some(crumb.folder);
        }
        x = button.right();
    }
    target
}

fn fitting_crumbs<'a>(
    painter: &Painter,
    tree: &'a Tree,
    open: NodeId,
    room: f32,
) -> Vec<Crumb<'a>> {
    let mut crumbs: Vec<_> = tree
        .ancestry(open)
        .into_iter()
        .map(|folder| {
            let name = tree.title(folder);
            let style = if folder == open { CURRENT } else { PARENT };
            Crumb {
                folder,
                name,
                label: text::measure(painter, name, style),
            }
        })
        .collect();
    let separator = text::measure(painter, "/", SEPARATOR).size().x + SEPARATOR_MARGIN * 2.0;
    let width = |crumbs: &[Crumb]| {
        let names: f32 = crumbs.iter().map(Crumb::width).sum();
        names + separator * (crumbs.len() - 1) as f32
    };
    if width(&crumbs) > room && crumbs.len() > 2 {
        crumbs[1].label = text::measure(painter, HIDDEN_FOLDERS, PARENT);
        while width(&crumbs) > room && crumbs.len() > 3 {
            let hidden = crumbs.remove(2);
            crumbs[1].folder = hidden.folder;
            crumbs[1].name = hidden.name;
        }
    }
    let excess = width(&crumbs) - room;
    if excess > 0.0
        && let Some(last) = crumbs.last_mut()
    {
        let room = last.label.size().x - excess;
        last.label = text::fit(painter, last.name, CURRENT, room)
            .unwrap_or_else(|| text::measure(painter, HIDDEN_FOLDERS, CURRENT));
    }
    crumbs
}
