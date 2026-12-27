use std::collections::HashMap;

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};

use crate::{
    format,
    tree::{NodeId, Tree},
};

const MAX_DEPTH: usize = 4;
const HEADER_HEIGHT: f64 = 24.0;
const PADDING: f64 = 4.0;
const GAP: f64 = 1.0;
const MIN_OPEN_WIDTH: f64 = 52.0;
const MIN_OPEN_HEIGHT: f64 = 46.0;
const MIN_DRAWN_SIDE: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub node: NodeId,
    pub depth: usize,
    pub open: bool,
    pub rect: Rect,
    pub undrawn: Undrawn,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Undrawn {
    pub count: usize,
    pub bytes: u64,
}

impl Undrawn {
    pub fn describe(self) -> Option<String> {
        let amount = format::size(self.bytes);
        match self.count {
            0 => None,
            1 => Some(format!("1 item too small to draw, {amount}")),
            count => Some(format!("{count} items too small to draw, {amount}")),
        }
    }
}

#[derive(Default)]
pub struct Layout {
    pub cells: Vec<Cell>,
    index: HashMap<NodeId, usize>,
}

impl Layout {
    pub fn new(tree: &Tree, focus: NodeId, size: Vec2) -> Self {
        let mut layout = Self::default();
        let area = Area {
            x: 0.0,
            y: 0.0,
            width: size.x.into(),
            height: size.y.into(),
        };
        layout.place(tree, focus, area, 0);
        layout
    }

    pub fn get(&self, node: NodeId) -> Option<&Cell> {
        self.index.get(&node).map(|&position| &self.cells[position])
    }

    pub fn deepest_at(&self, point: Pos2) -> Option<&Cell> {
        self.cells
            .iter()
            .filter(|cell| cell.rect.contains(point))
            .max_by_key(|cell| cell.depth)
    }

    fn place(&mut self, tree: &Tree, id: NodeId, area: Area, depth: usize) {
        let node = tree.node(id);
        let is_focus = depth == 0;
        let has_room = area.width > MIN_OPEN_WIDTH && area.height > MIN_OPEN_HEIGHT;
        let open = node.has_children() && depth < MAX_DEPTH && (is_focus || has_room);
        let position = self.cells.len();
        self.index.insert(id, position);
        self.cells.push(Cell {
            node: id,
            depth,
            open,
            rect: area.rect(),
            undrawn: Undrawn::default(),
        });
        if !open {
            return;
        }
        let inner = if is_focus { area } else { area.below_header() };
        let mut undrawn = Undrawn {
            count: node.children().len(),
            bytes: node.bytes,
        };
        for (child, child_area) in squarify(tree, id, inner) {
            if child_area.width > MIN_DRAWN_SIDE && child_area.height > MIN_DRAWN_SIDE {
                undrawn.count -= 1;
                undrawn.bytes = undrawn.bytes.saturating_sub(tree.node(child).bytes);
                self.place(tree, child, child_area.shrink(GAP), depth + 1);
            }
        }
        self.cells[position].undrawn = undrawn;
    }
}

#[derive(Clone, Copy)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Area {
    fn rect(self) -> Rect {
        Rect::from_min_size(
            pos2(self.x as f32, self.y as f32),
            vec2(self.width as f32, self.height as f32),
        )
    }

    fn below_header(self) -> Self {
        Self {
            x: self.x + PADDING,
            y: self.y + HEADER_HEIGHT,
            width: self.width - PADDING * 2.0,
            height: self.height - HEADER_HEIGHT - PADDING,
        }
    }

    fn shrink(self, margin: f64) -> Self {
        Self {
            x: self.x + margin,
            y: self.y + margin,
            width: self.width - margin * 2.0,
            height: self.height - margin * 2.0,
        }
    }
}

fn squarify(tree: &Tree, folder: NodeId, area: Area) -> Vec<(NodeId, Area)> {
    let total = tree.node(folder).bytes as f64;
    if total <= 0.0 || area.width <= 0.0 || area.height <= 0.0 {
        return Vec::new();
    }
    let scale = area.width * area.height / total;
    let drawable: Vec<_> = tree
        .node(folder)
        .children()
        .map(|id| (id, tree.node(id).bytes as f64 * scale))
        .take_while(|&(_, surface)| surface > MIN_DRAWN_SIDE * MIN_DRAWN_SIDE)
        .collect();
    let mut waiting = drawable.as_slice();
    let mut free = area;
    let mut placed = Vec::with_capacity(drawable.len());
    while !waiting.is_empty() {
        let side = free.width.min(free.height);
        let (row, rest) = waiting.split_at(best_row_length(waiting, side));
        waiting = rest;
        let thickness = row.iter().map(|(_, surface)| surface).sum::<f64>() / side;
        let stacked = free.width >= free.height;
        let mut offset = 0.0;
        for &(id, surface) in row {
            let length = surface / thickness;
            let spot = if stacked {
                Area {
                    x: free.x,
                    y: free.y + offset,
                    width: thickness,
                    height: length,
                }
            } else {
                Area {
                    x: free.x + offset,
                    y: free.y,
                    width: length,
                    height: thickness,
                }
            };
            placed.push((id, spot));
            offset += length;
        }
        if stacked {
            free.x += thickness;
            free.width -= thickness;
        } else {
            free.y += thickness;
            free.height -= thickness;
        }
    }
    placed
}

fn best_row_length(waiting: &[(NodeId, f64)], side: f64) -> usize {
    let largest = waiting[0].1;
    let mut sum = largest;
    let mut worst = worst_ratio(largest, largest, sum, side);
    for (position, &(_, surface)) in waiting.iter().enumerate().skip(1) {
        let next = worst_ratio(largest, surface, sum + surface, side);
        if next > worst {
            return position;
        }
        sum += surface;
        worst = next;
    }
    waiting.len()
}

fn worst_ratio(largest: f64, smallest: f64, sum: f64, side: f64) -> f64 {
    let side_squared = side * side;
    let sum_squared = sum * sum;
    (side_squared * largest / sum_squared).max(sum_squared / (side_squared * smallest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Items, ROOT_ITEM};

    #[test]
    fn what_is_too_small_to_draw_is_counted_in_its_folder() {
        let mut items = Items::default();
        items.add(ROOT_ITEM, "large", 1_000_000_000);
        for file in 0..300 {
            items.add(ROOT_ITEM, &format!("small {file}"), 7);
        }
        let tree = Tree::new(&items, &[]);
        let layout = Layout::new(&tree, tree.root(), vec2(800.0, 600.0));
        let undrawn = layout.get(tree.root()).unwrap().undrawn;
        assert_eq!((undrawn.count, undrawn.bytes), (300, 2100));
        let large = layout.get(tree.find("/large").unwrap()).unwrap();
        assert_eq!(large.undrawn.describe(), None);
    }
}
