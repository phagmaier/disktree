use std::collections::HashMap;

use eframe::egui::{Rect, lerp, pos2};

use crate::{
    layout::{Cell, Layout},
    tree::NodeId,
};

const DURATION: f64 = 0.42;
const FADE_SPEED: f32 = 1.15;
const INVISIBLE: f32 = 0.01;

#[derive(Clone, Copy)]
pub struct Frame {
    pub cell: Cell,
    pub rect: Rect,
    pub opacity: f32,
}

struct Movement {
    cell: Cell,
    from: Rect,
    from_opacity: f32,
    to_opacity: f32,
}

pub struct Transition {
    movements: Vec<Movement>,
    started: f64,
    duration: f64,
}

impl Transition {
    pub fn still(layout: &Layout) -> Self {
        let movements = layout
            .cells
            .iter()
            .map(|&cell| Movement {
                cell,
                from: cell.rect,
                from_opacity: 1.0,
                to_opacity: 1.0,
            })
            .collect();
        Self {
            movements,
            started: 0.0,
            duration: 0.0,
        }
    }

    pub fn between(
        shown: &[Frame],
        next: &Layout,
        previous_focus: NodeId,
        focus: NodeId,
        now: f64,
    ) -> Self {
        let before: HashMap<_, _> = shown.iter().map(|frame| (frame.cell.node, frame)).collect();
        let anchor = [previous_focus, focus].into_iter().find_map(|node| {
            let old = before.get(&node)?.rect;
            let new = next.get(node)?.rect;
            (old != new).then_some((old, new))
        });
        let (old, new) = anchor.unwrap_or((Rect::ZERO, Rect::ZERO));

        let mut movements: Vec<_> = next
            .cells
            .iter()
            .map(|&cell| match before.get(&cell.node) {
                Some(frame) => Movement {
                    cell,
                    from: frame.rect,
                    from_opacity: frame.opacity,
                    to_opacity: 1.0,
                },
                None => Movement {
                    cell,
                    from: carry(cell.rect, new, old),
                    from_opacity: 0.0,
                    to_opacity: 1.0,
                },
            })
            .collect();
        movements.extend(
            shown
                .iter()
                .filter(|frame| next.get(frame.cell.node).is_none())
                .map(|frame| Movement {
                    cell: Cell {
                        rect: carry(frame.rect, old, new),
                        ..frame.cell
                    },
                    from: frame.rect,
                    from_opacity: frame.opacity,
                    to_opacity: 0.0,
                }),
        );
        movements.sort_by_key(|movement| movement.cell.depth);
        Self {
            movements,
            started: now,
            duration: DURATION,
        }
    }

    pub fn is_moving(&self, now: f64) -> bool {
        self.progress(now) < 1.0
    }

    pub fn frames(&self, now: f64) -> Vec<Frame> {
        let progress = self.progress(now);
        let eased = 1.0 - (1.0 - progress).powi(4);
        let faded = (eased * FADE_SPEED).min(1.0);
        self.movements
            .iter()
            .map(|movement| Frame {
                cell: movement.cell,
                rect: if progress < 1.0 {
                    movement.from.lerp_towards(&movement.cell.rect, eased)
                } else {
                    movement.cell.rect
                },
                opacity: lerp(movement.from_opacity..=movement.to_opacity, faded),
            })
            .filter(|frame| frame.opacity >= INVISIBLE)
            .collect()
    }

    fn progress(&self, now: f64) -> f32 {
        if self.duration <= 0.0 {
            return 1.0;
        }
        ((now - self.started) / self.duration).clamp(0.0, 1.0) as f32
    }
}

fn carry(rect: Rect, from: Rect, to: Rect) -> Rect {
    if from.width() <= 0.0 || from.height() <= 0.0 {
        return rect;
    }
    let scale = to.size() / from.size();
    let point = |x: f32, y: f32| {
        pos2(
            to.left() + (x - from.left()) * scale.x,
            to.top() + (y - from.top()) * scale.y,
        )
    };
    Rect::from_min_max(
        point(rect.left(), rect.top()),
        point(rect.right(), rect.bottom()),
    )
}
