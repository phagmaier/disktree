use std::sync::Arc;

use eframe::egui::{
    Color32, CursorIcon, Galley, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui,
    Vec2, emath::GuiRounding, epaint::RectShape, pos2, vec2,
};

use crate::{
    format,
    layout::Layout,
    stripes::Stripes,
    text::{self, TextStyle},
    theme::{BACKGROUND, INK, LINE, MID, SURFACE, TILE_INK, kind_color},
    transition::{Frame, Transition},
    tree::{Kind, Node, NodeId, Tree},
};

const FOLDER_NAME: TextStyle = TextStyle::new(13.0, 700.0);
const FOLDER_SIZE: TextStyle = TextStyle::new(13.0, 500.0);
const SHORT_NAME: TextStyle = TextStyle::new(12.5, 600.0);
const SHORT_SIZE: TextStyle = TextStyle::new(12.5, 500.0);
const BLOCK_NAME: TextStyle = TextStyle::new(13.5, 600.0);
const AMOUNT_WEIGHT: f32 = 800.0;
const AMOUNT_SIZE_STEP: f32 = 0.5;

pub struct Map {
    focus: NodeId,
    size: Vec2,
    layout: Layout,
    transition: Transition,
}

impl Map {
    pub fn new(focus: NodeId) -> Self {
        let layout = Layout::default();
        let transition = Transition::still(&layout);
        Self {
            focus,
            size: Vec2::ZERO,
            layout,
            transition,
        }
    }

    pub fn focus(&self) -> NodeId {
        self.focus
    }

    pub fn is_moving(&self, now: f64) -> bool {
        self.transition.is_moving(now)
    }

    pub fn replace(&mut self, tree: &Tree, focus: NodeId) {
        self.focus = focus;
        self.layout = Layout::new(tree, focus, self.size);
        self.transition = Transition::still(&self.layout);
    }

    pub fn zoom(&mut self, tree: &Tree, focus: NodeId, now: f64) {
        if focus == self.focus {
            return;
        }
        let shown = self.transition.frames(now);
        let next = Layout::new(tree, focus, self.size);
        self.transition = Transition::between(&shown, &next, self.focus, focus, now);
        self.layout = next;
        self.focus = focus;
    }

    pub fn show(&mut self, ui: &Ui, tree: &Tree, stripes: &Stripes, area: Rect) -> Option<NodeId> {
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
        painter.rect_filled(painter.clip_rect(), 0.0, BACKGROUND);
        for frame in self.transition.frames(now) {
            let mut faded = painter.clone();
            faded.set_opacity(frame.opacity);
            Block {
                painter: &faded,
                node: tree.node(frame.cell.node),
                name: tree.name(frame.cell.node),
                rect: frame.rect.translate(origin.to_vec2()),
                moving,
            }
            .paint(&frame, stripes, origin);
        }

        let response = ui.interact(area, Id::unique("map"), Sense::click());
        let pointer = response.hover_pos()?;
        let node = self.layout.deepest_at((pointer - origin).to_pos2())?.node;
        let can_open = node != self.focus && tree.node(node).has_children();
        if can_open {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        (can_open && response.clicked()).then_some(node)
    }
}

struct Block<'a> {
    painter: &'a Painter,
    node: &'a Node,
    name: &'a str,
    rect: Rect,
    moving: bool,
}

impl Block<'_> {
    fn paint(&self, frame: &Frame, stripes: &Stripes, origin: Pos2) {
        if frame.cell.depth == 0 {
            return;
        }
        if frame.cell.open {
            self.fill(self.painter, self.rect, SURFACE, Stroke::new(1.0, LINE));
            self.label_folder();
            return;
        }
        let color = kind_color(self.node.kind);
        self.fill(self.painter, self.rect, color, Stroke::NONE);
        if self.node.reclaimable {
            stripes.cover(self.painter, self.settle(self.rect), origin);
        }
        self.label_block(color);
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
            let color = kind_color(self.node.kind);
            self.fill(self.painter, marker, color, Stroke::NONE);
            left += 15.0;
        }
        let mut right = max.x - 9.0;
        if self.rect.width() > 120.0 {
            let amount = text::measure(self.painter, &format::size(self.node.bytes), FOLDER_SIZE);
            let width = amount.size().x;
            self.write(self.painter, right - width, baseline, amount, MID);
            right -= width + 10.0;
        }
        if let Some(name) = text::fit(self.painter, self.name, FOLDER_NAME, right - left) {
            self.write(self.painter, left, baseline, name, INK);
        }
    }

    fn label_block(&self, fill: Color32) {
        let (width, height) = (self.rect.width(), self.rect.height());
        if width < 34.0 || height < 15.0 {
            return;
        }
        let painter = self.painter.with_clip_rect(self.rect);
        let color = if self.node.kind == Kind::Mixed {
            INK
        } else {
            TILE_INK
        };
        let backing = self.node.reclaimable.then_some(fill);
        let padding = if width > 70.0 && height > 44.0 {
            10.0
        } else {
            6.0
        };
        let room = width - padding * 2.0;
        let left = self.rect.left() + padding;
        let amount = format::size(self.node.bytes);
        let write = |galley: Arc<Galley>, x, baseline, size: f32| {
            if let Some(backing) = backing {
                let behind = Rect::from_min_size(
                    pos2(x - 4.0, baseline - size),
                    vec2(galley.size().x + 8.0, size * 1.28),
                );
                self.fill(&painter, behind, backing, Stroke::NONE);
            }
            self.write(&painter, x, baseline, galley, color);
        };

        if height < 54.0 {
            let baseline = self.rect.center().y + 4.5;
            let Some(name) = text::fit(&painter, self.name, SHORT_NAME, room) else {
                return;
            };
            let name_width = name.size().x;
            write(name, left, baseline, 12.5);
            let amount = text::measure(&painter, &amount, SHORT_SIZE);
            let amount_width = amount.size().x;
            if name_width + amount_width + 10.0 < room {
                let x = self.rect.right() - padding - amount_width;
                write(amount, x, baseline, 12.5);
            }
            return;
        }

        let top = self.rect.top() + padding;
        if let Some(name) = text::fit(&painter, self.name, BLOCK_NAME, room) {
            write(name, left, top + 11.0, 13.5);
        }
        let mut size = ((width * height).sqrt() / 6.5).clamp(14.0, 38.0);
        let natural = text::measure(&painter, &amount, amount_style(size))
            .size()
            .x;
        if natural > room {
            size = (size * room / natural).max(12.0);
        }
        let amount = text::measure(&painter, &amount, amount_style(size));
        if amount.size().x <= room && height > padding * 2.0 + 16.0 + size * 0.8 {
            write(amount, left, top + 17.0 + size * 0.86, size * 0.9);
        }
    }
}

fn amount_style(size: f32) -> TextStyle {
    let stepped = (size / AMOUNT_SIZE_STEP).floor() * AMOUNT_SIZE_STEP;
    TextStyle::new(stepped, AMOUNT_WEIGHT)
}
