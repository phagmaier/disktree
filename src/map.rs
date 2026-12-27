use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui::{
    Color32, CursorIcon, Event, EventFilter, Galley, Id, Key, Modifiers, Painter, Pos2, Rect, Role,
    Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, emath::GuiRounding, epaint::RectShape,
    pos2, vec2,
};

use crate::{
    changes::{Changes, Highlight},
    cleanup_list::CleanupList,
    format,
    layout::{Layout, Undrawn},
    panel::Reaction,
    reclaim::Reclaim,
    stripes::Stripes,
    text::{self, TextStyle},
    theme::{self, Palette, TILE_INK, kind_color},
    transition::{Frame, Transition},
    tree::{Kind, Node, NodeId, Tree},
};

const FOLDER_NAME: TextStyle = TextStyle::new(13.0, 700.0);
const FOLDER_SIZE: TextStyle = TextStyle::new(13.0, 500.0);
const SHORT_NAME: TextStyle = TextStyle::new(12.5, 600.0);
const SHORT_SIZE: TextStyle = TextStyle::new(12.5, 500.0);
const BLOCK_NAME: TextStyle = TextStyle::new(13.5, 600.0);
const FOLDER_LABEL_HEIGHT: f32 = 24.0;
const BLOCK_LABEL_HEIGHT: f32 = 72.0;
const AMOUNT_WEIGHT: f32 = 800.0;
const AMOUNT_SIZE_STEP: f32 = 0.5;
const NEW_LABEL_TIME: Duration = Duration::from_millis(3);
const NOTICEABLE_SIDE: f32 = 12.0;
const LEAST_OUTLINE: f32 = 10.0;
const SELECTION_WIDTH: f32 = 3.0;
const INNER_EDGE: f32 = 2.0;
const LEAST_TOLD_CHANGE: u64 = 50_000_000;
const TIP_NAME: TextStyle = TextStyle::new(14.0, 700.0);
const TIP_BODY: TextStyle = TextStyle::new(13.0, 400.0);
const TIP_WIDTH: f32 = 320.0;
const TIP_PADDING: Vec2 = vec2(13.0, 9.0);
const TIP_RULE: f32 = 2.0;
const TIP_NAME_HEIGHT: f32 = 19.6;
const TIP_LINE_HEIGHT: f32 = 18.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Open(NodeId),
    GoUp,
    Select(NodeId),
    Reveal(NodeId),
    Toggle(NodeId),
}

#[derive(Clone, Copy)]
struct Pointed {
    node: NodeId,
    position: Pos2,
}

pub struct Map {
    pub kind: Option<Kind>,
    focus: NodeId,
    selected: Option<NodeId>,
    pointed: Option<Pointed>,
    labelled: HashSet<NodeId>,
    size: Vec2,
    layout: Layout,
    transition: Transition,
}

impl Map {
    pub fn new(focus: NodeId) -> Self {
        let layout = Layout::default();
        let transition = Transition::still(&layout);
        Self {
            kind: None,
            focus,
            selected: None,
            pointed: None,
            labelled: HashSet::new(),
            size: Vec2::ZERO,
            layout,
            transition,
        }
    }

    pub fn focus(&self) -> NodeId {
        self.focus
    }

    pub fn selected(&self) -> Option<NodeId> {
        self.selected
    }

    pub fn select(&mut self, node: Option<NodeId>) {
        self.selected = node;
    }

    pub fn is_noticeable(&self, node: NodeId) -> bool {
        self.layout.get(node).is_some_and(|cell| {
            cell.rect.width() >= NOTICEABLE_SIDE && cell.rect.height() >= NOTICEABLE_SIDE
        })
    }

    pub fn is_drawn(&self, node: NodeId) -> bool {
        self.layout.get(node).is_some()
    }

    pub fn undrawn_inside(&self, node: NodeId) -> Undrawn {
        self.layout
            .get(node)
            .map(|cell| cell.undrawn)
            .unwrap_or_default()
    }

    pub fn is_moving(&self, now: f64) -> bool {
        self.transition.is_moving(now)
    }

    pub fn replace(&mut self, tree: &Tree, focus: NodeId, selected: Option<NodeId>) {
        self.focus = focus;
        self.selected = selected;
        self.pointed = None;
        self.labelled.clear();
        self.layout = Layout::new(tree, focus, self.size);
        self.transition = Transition::still(&self.layout);
    }

    pub fn zoom(&mut self, tree: &Tree, focus: NodeId, now: f64, is_animated: bool) {
        self.selected = None;
        if focus == self.focus {
            return;
        }
        let shown = self.transition.frames(now);
        let next = Layout::new(tree, focus, self.size);
        self.transition = if is_animated {
            Transition::between(&shown, &next, self.focus, focus, now)
        } else {
            Transition::still(&next)
        };
        self.layout = next;
        self.focus = focus;
    }

    pub fn show(
        &mut self,
        ui: &Ui,
        tree: &Tree,
        stripes: &Stripes,
        highlight: Option<&Highlight>,
        list: &CleanupList,
        area: Rect,
    ) -> Option<Request> {
        let palette = theme::palette(ui.ctx());
        if area.size() != self.size {
            self.size = area.size();
            self.layout = Layout::new(tree, self.focus, self.size);
            self.transition = Transition::still(&self.layout);
        }
        let origin = area.min.round_to_pixels(ui.pixels_per_point());
        let now = ui.input(|input| input.time);
        let moving = self.transition.is_moving(now);
        ui.ctx()
            .tessellation_options_mut(|options| options.round_text_to_pixels = !moving);
        if moving {
            ui.ctx().request_repaint();
        }

        let painter = ui.painter_at(Rect::from_min_size(origin, area.size()));
        painter.rect_filled(painter.clip_rect(), 0.0, palette.background);
        let labelled_before = std::mem::take(&mut self.labelled);
        let mut spent = Duration::ZERO;
        for frame in self.transition.frames(now) {
            let rect = frame.rect.translate(origin.to_vec2());
            if !rect.intersects(painter.clip_rect()) {
                continue;
            }
            let mut faded = painter.clone();
            faded.set_opacity(frame.opacity);
            let node = frame.cell.node;
            let block = Block {
                painter: &faded,
                palette,
                node: tree.node(node),
                name: tree.title(node),
                rect,
                moving,
                is_dimmed: self.kind.is_some_and(|kind| tree.node(node).kind != kind)
                    || highlight.is_some_and(|highlight| !highlight.covers(tree, node)),
                is_listed: !frame.cell.open && list.covers(tree, node),
            };
            block.paint(&frame, stripes, origin);
            let is_due = !moving || labelled_before.contains(&node) || spent < NEW_LABEL_TIME;
            if is_due && block.has_label(&frame) {
                let started = Instant::now();
                block.label(&frame);
                spent += started.elapsed();
                self.labelled.insert(node);
            }
        }

        let id = Id::unique("map");
        let from_keys = self.read_keys(ui, tree, id);
        let response = ui.interact(area, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, self.describe(tree)));
        if response.has_focus() {
            let own_keys = EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
                tab: false,
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, own_keys));
            if response.gained_focus() {
                ui.ctx().request_repaint();
            }
        }

        let node_at = |position: Pos2| {
            let cell = self.layout.deepest_at((position - origin).to_pos2())?;
            (cell.node != self.focus).then_some(Pointed {
                node: cell.node,
                position,
            })
        };
        let clicked = response
            .interact_pointer_pos()
            .filter(|_| response.clicked())
            .and_then(node_at)
            .map(|pointed| activate(tree, pointed.node));
        self.pointed = response.hover_pos().and_then(node_at);
        if self.pointed.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        from_keys.or(clicked)
    }

    fn describe(&self, tree: &Tree) -> String {
        let place = tree.title(self.focus);
        let selected = self.selected.map_or_else(
            || "nothing selected".to_owned(),
            |node| {
                let size = format::size(tree.node(node).bytes);
                format!("{} selected, {size}", tree.title(node))
            },
        );
        format!(
            "Disk map of {place}, {selected}. \
             Arrow keys move, Enter opens, Backspace goes up, \
             Space adds to or removes from the cleanup list."
        )
    }

    fn read_keys(&self, ui: &Ui, tree: &Tree, id: Id) -> Option<Request> {
        if ui.ctx().text_edit_focused() {
            return None;
        }
        let focused = ui.memory(|memory| memory.focused());
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::Backspace) || pressed(Key::Escape) {
            return Some(Request::GoUp);
        }
        if focused.is_some_and(|focused| focused != id) {
            return None;
        }
        if pressed(Key::Enter) {
            return self.selected.map(|node| activate(tree, node));
        }
        if is_first_press(ui, Key::Space) && pressed(Key::Space) {
            return self.selected.map(Request::Toggle);
        }
        if pressed(Key::ArrowRight) || pressed(Key::ArrowDown) {
            return self.sibling(tree, 1).map(Request::Select);
        }
        if pressed(Key::ArrowLeft) || pressed(Key::ArrowUp) {
            return self.sibling(tree, -1).map(Request::Select);
        }
        None
    }

    fn sibling(&self, tree: &Tree, step: isize) -> Option<NodeId> {
        let folder = self
            .selected
            .and_then(|node| tree.node(node).parent)
            .filter(|&parent| self.layout.get(parent).is_some_and(|cell| cell.open))
            .unwrap_or(self.focus);
        let siblings: Vec<_> = tree
            .node(folder)
            .children()
            .filter(|&child| self.is_drawn(child))
            .collect();
        let current = siblings
            .iter()
            .position(|&sibling| Some(sibling) == self.selected);
        let next = current.map_or(0, |position| {
            (position as isize + step).rem_euclid(siblings.len() as isize) as usize
        });
        siblings.get(next).copied()
    }

    pub fn mark(
        &self,
        ui: &Ui,
        tree: &Tree,
        changes: Option<&Changes>,
        area: Rect,
        listed: &Reaction,
    ) {
        let palette = theme::palette(ui.ctx());
        if ui.memory(|memory| memory.has_focus(Id::unique("map"))) {
            let ring = area.expand(4.0);
            let stroke = Stroke::new(2.0, palette.ink);
            ui.painter()
                .rect_stroke(ring, 0.0, stroke, StrokeKind::Inside);
        }
        if self.is_moving(ui.input(|input| input.time)) {
            return;
        }
        let origin = area.min.round_to_pixels(ui.pixels_per_point());
        let painter = ui.painter_at(Rect::from_min_size(origin, area.size()));
        let pointed = listed
            .hovered
            .or(self.pointed.map(|pointed| pointed.node))
            .or(listed.focused);
        let outline = |node| {
            self.outline(tree, node).map(|rect| {
                rect.translate(origin.to_vec2())
                    .round_to_pixels(painter.pixels_per_point())
            })
        };
        if let Some(rect) = pointed.and_then(outline) {
            painter.rect_stroke(rect, 0.0, Stroke::new(2.0, palette.ink), StrokeKind::Inside);
        }
        let selected = self.selected.and_then(outline);
        if let Some(rect) = selected {
            let edge = Stroke::new(SELECTION_WIDTH, palette.red);
            painter.rect_stroke(rect, 0.0, edge, StrokeKind::Inside);
            let inside = rect.shrink(SELECTION_WIDTH);
            let dark = Stroke::new(INNER_EDGE, TILE_INK);
            painter.rect_stroke(inside, 0.0, dark, StrokeKind::Inside);
        }
        if let Some(pointed) = self.pointed {
            self.show_tip(&painter, tree, changes, pointed, selected);
        }
    }

    fn outline(&self, tree: &Tree, node: NodeId) -> Option<Rect> {
        let cell = std::iter::successors(Some(node), |&node| tree.node(node).parent)
            .find_map(|node| self.layout.get(node))
            .filter(|cell| cell.node != self.focus)?;
        let missing = (Vec2::splat(LEAST_OUTLINE) - cell.rect.size()).max(Vec2::ZERO);
        Some(cell.rect.expand2(missing / 2.0))
    }

    fn show_tip(
        &self,
        painter: &Painter,
        tree: &Tree,
        changes: Option<&Changes>,
        pointed: Pointed,
        selected: Option<Rect>,
    ) {
        let palette = theme::palette(painter.ctx());
        let node = tree.node(pointed.node);
        let whole = tree.node(self.focus).bytes.max(1);
        let share = format::share(node.bytes as f64 / whole as f64);
        let size = format!("{}, {share} of this view", format::size(node.bytes));
        let undrawn = self.undrawn_inside(pointed.node).describe();
        let room = TIP_WIDTH - TIP_PADDING.x * 2.0;
        let line = |content: &str, style, color, height, rows| {
            let galley = text::paragraph(painter, &[(content, style, color)], room, height, rows);
            (style.baseline_in_line(0.0, height), galley)
        };
        let mut lines = vec![
            line(
                tree.title(pointed.node),
                TIP_NAME,
                palette.ink,
                TIP_NAME_HEIGHT,
                3,
            ),
            line(&size, TIP_BODY, palette.mid, TIP_LINE_HEIGHT, 1),
        ];
        let change = changes.and_then(|changes| {
            let change = changes.of(tree, pointed.node);
            let since = format::local_day(changes.since);
            (change.amount() >= LEAST_TOLD_CHANGE)
                .then(|| format!("{} since {since}", change.describe()))
        });
        lines.extend(change.map(|text| line(&text, TIP_BODY, palette.mid, TIP_LINE_HEIGHT, 1)));
        let cost = node.reclaim.map(Reclaim::cost);
        lines.extend(cost.map(|text| line(text, TIP_BODY, palette.mid, TIP_LINE_HEIGHT, 2)));
        lines.extend(undrawn.map(|text| line(&text, TIP_BODY, palette.mid, TIP_LINE_HEIGHT, 2)));

        let size = lines.iter().fold(Vec2::ZERO, |size, (_, line)| {
            vec2(size.x.max(line.size().x), size.y + line.size().y)
        }) + TIP_PADDING * 2.0
            + vec2(0.0, TIP_RULE);
        let stage = painter.clip_rect();
        let left = (pointed.position.x + 16.0)
            .min(stage.right() - size.x - 4.0)
            .max(stage.left());
        let below = pointed.position.y + 18.0;
        let above = (pointed.position.y - size.y - 10.0).max(stage.top());
        let before = pointed.position.x - size.x - 16.0;
        let tip = [left, before]
            .into_iter()
            .flat_map(|x| [below, above].map(|y| Rect::from_min_size(pos2(x, y), size)))
            .find(|tip| {
                stage.contains_rect(*tip) && selected.is_none_or(|rect| !rect.intersects(*tip))
            })
            .unwrap_or_else(|| {
                let top = if below + size.y > stage.bottom() {
                    above
                } else {
                    below
                };
                Rect::from_min_size(pos2(left, top), size)
            })
            .round_to_pixels(painter.pixels_per_point());
        painter.rect(
            tip,
            0.0,
            palette.deep,
            Stroke::new(1.0, palette.line),
            StrokeKind::Inside,
        );
        painter.rect_filled(tip.with_max_y(tip.top() + TIP_RULE), 0.0, palette.ink);
        let mut y = tip.top() + TIP_RULE + TIP_PADDING.y;
        for (baseline, line) in lines {
            let height = line.size().y;
            text::draw(
                painter,
                tip.left() + TIP_PADDING.x,
                y + baseline,
                line,
                palette.ink,
            );
            y += height;
        }
    }
}

fn is_first_press(ui: &Ui, wanted: Key) -> bool {
    ui.input(|input| {
        input.events.iter().any(|event| {
            matches!(event, Event::Key { key, pressed: true, repeat: false, .. } if *key == wanted)
        })
    })
}

fn activate(tree: &Tree, node: NodeId) -> Request {
    if tree.node(node).has_children() {
        Request::Open(node)
    } else {
        Request::Select(node)
    }
}

struct Block<'a> {
    painter: &'a Painter,
    palette: Palette,
    node: &'a Node,
    name: &'a str,
    rect: Rect,
    moving: bool,
    is_dimmed: bool,
    is_listed: bool,
}

impl Block<'_> {
    fn paint(&self, frame: &Frame, stripes: &Stripes, origin: Pos2) {
        if frame.cell.depth == 0 {
            return;
        }
        if frame.cell.open {
            self.fill(
                self.painter,
                self.rect,
                self.palette.surface,
                Stroke::new(1.0, self.palette.line),
            );
            return;
        }
        if self.is_listed {
            let edge = Stroke::new(1.0, self.color(self.palette.mid));
            self.fill(self.painter, self.rect, self.palette.surface, edge);
            return;
        }
        self.fill(
            self.painter,
            self.rect,
            self.color(self.palette.dim()),
            Stroke::NONE,
        );
        if self.has_stripes() {
            stripes.cover(self.painter, self.settle(self.rect), origin);
        }
    }

    fn color(&self, when_dimmed: Color32) -> Color32 {
        if self.is_dimmed {
            when_dimmed
        } else {
            kind_color(self.node.kind)
        }
    }

    fn has_stripes(&self) -> bool {
        self.node.is_offered() && !self.is_dimmed && !self.is_listed
    }

    fn has_label(&self, frame: &Frame) -> bool {
        if frame.cell.depth == 0 {
            return false;
        }
        let height = if frame.cell.open {
            FOLDER_LABEL_HEIGHT
        } else if self.rect.width() < 34.0 || self.rect.height() < 24.0 {
            return false;
        } else {
            self.rect.height().min(BLOCK_LABEL_HEIGHT)
        };
        let label = self.rect.with_max_y(self.rect.top() + height);
        label.intersects(self.painter.clip_rect())
    }

    fn label(&self, frame: &Frame) {
        if frame.cell.open {
            self.label_folder();
        } else {
            self.label_block();
        }
    }

    fn settle(&self, rect: Rect) -> Rect {
        if self.moving {
            rect
        } else {
            rect.round_to_pixels(self.painter.pixels_per_point())
        }
    }

    fn fill(&self, painter: &Painter, rect: Rect, color: Color32, stroke: Stroke) {
        let shape = RectShape::new(self.settle(rect), 0.0, color, stroke, StrokeKind::Inside)
            .with_round_to_pixels(!self.moving);
        painter.add(Shape::Rect(shape));
    }

    fn write(&self, painter: &Painter, x: f32, baseline: f32, galley: Arc<Galley>, color: Color32) {
        if self.moving {
            text::draw_gliding(painter, x, baseline, galley, color);
        } else {
            text::draw(painter, x, baseline, galley, color);
        }
    }

    fn label_folder(&self) {
        let Rect { min, max } = self.rect;
        let baseline = min.y + 17.0;
        let mut left = min.x + 9.0;
        if self.node.kind != Kind::Mixed {
            let marker = Rect::from_min_size(pos2(left, min.y + 8.0), vec2(9.0, 9.0));
            self.fill(
                self.painter,
                marker,
                self.color(self.palette.line),
                Stroke::NONE,
            );
            left += 15.0;
        }
        let right = max.x - 9.0;
        let fit = |room| text::fit_name(self.painter, self.name, FOLDER_NAME, room);
        if self.rect.width() > 120.0 {
            let amount = text::measure(self.painter, &format::size(self.node.bytes), FOLDER_SIZE);
            let x = right - amount.size().x;
            if let Some(name) = fit(x - left - 10.0) {
                self.write(self.painter, left, baseline, name, self.palette.ink);
                self.write(self.painter, x, baseline, amount, self.palette.mid);
                return;
            }
        }
        if let Some(name) = fit(right - left) {
            self.write(self.painter, left, baseline, name, self.palette.ink);
        }
    }

    fn label_block(&self) {
        let (width, height) = (self.rect.width(), self.rect.height());
        let painter = self.painter;
        let color = if self.is_listed {
            self.palette.ink
        } else if self.is_dimmed {
            self.palette.mid
        } else if self.node.kind == Kind::Mixed {
            self.palette.ink
        } else {
            TILE_INK
        };
        let backing = self.has_stripes().then(|| kind_color(self.node.kind));
        let padding = if width > 70.0 && height >= 54.0 {
            10.0
        } else {
            7.0
        };
        let room = width - padding * 2.0;
        let left = self.rect.left() + padding;
        let write = |galley: Arc<Galley>, x, baseline, size: f32| {
            if let Some(backing) = backing {
                let behind = Rect::from_min_size(
                    pos2(x - 4.0, baseline - size),
                    vec2(galley.size().x + 8.0, size * 1.28),
                );
                self.fill(painter, behind, backing, Stroke::NONE);
            }
            self.write(painter, x, baseline, galley, color);
        };

        if height < 46.0 || room < 44.0 {
            let Some(name) = text::fit_name(painter, self.name, SHORT_NAME, room) else {
                return;
            };
            let baseline = self.rect.center().y + 4.5;
            let remaining = room - name.size().x - 10.0;
            write(name, left, baseline, 12.5);
            if remaining >= 36.0 {
                let amount = text::measure(painter, &format::size(self.node.bytes), SHORT_SIZE);
                if amount.size().x <= remaining {
                    let x = self.rect.right() - padding - amount.size().x;
                    write(amount, x, baseline, 12.5);
                }
            }
            return;
        }

        let Some(name) = text::fit_name(painter, self.name, BLOCK_NAME, room) else {
            return;
        };
        let top = self.rect.top() + padding;
        write(name, left, top + 11.0, 13.5);

        let amount = format::size(self.node.bytes);
        let max_size = (height - padding * 2.0 - 17.0).min(38.0);
        let mut size = ((width * height).sqrt() / 6.5).clamp(14.0, max_size);
        let mut label = text::measure(painter, &amount, amount_style(size));
        if label.size().x > room {
            size = (size * room / label.size().x).max(13.0);
            label = text::measure(painter, &amount, amount_style(size));
        }
        if label.size().x > room {
            return;
        }
        write(label, left, top + 17.0 + size * 0.86, size * 0.9);
        if self.is_listed && height > padding * 2.0 + 48.0 + size {
            let note = text::measure(painter, "In cleanup list", SHORT_SIZE);
            if note.size().x <= room {
                write(note, left, self.rect.bottom() - padding - 2.0, 12.5);
            }
        }
    }
}

fn amount_style(size: f32) -> TextStyle {
    let stepped = (size / AMOUNT_SIZE_STEP).floor() * AMOUNT_SIZE_STEP;
    TextStyle::new(stepped, AMOUNT_WEIGHT)
}
