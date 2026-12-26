use eframe::egui::{
    self, CentralPanel, Color32, Context, Id, Key, Painter, Rect, Role, Sense, Stroke, StrokeKind,
    Ui, WidgetInfo, pos2, vec2,
};

use crate::{
    format,
    map::Map,
    sample,
    stripes::Stripes,
    text::{self, TextStyle},
    theme::{BACKGROUND, INK, LEGEND, LINE, MID, SURFACE, kind_color},
    tree::{Kind, NodeId, Tree},
};

const START_FOLDER: &str = "/home/phagmaier";
const SIDE: f32 = 24.0;
const LINE_HEIGHT: f32 = 19.6;
const TOP_ROW: Rect = Rect::from_min_max(pos2(0.0, 18.0), pos2(0.0, 61.7));
const CAPACITY_TOP: f32 = 73.7;
const CAPACITY_HEIGHT: f32 = 12.0;
const LEGEND_TOP: f32 = 97.7;
const LEGEND_LINE: f32 = 18.2;
const LEGEND_ROW_GAP: f32 = 6.0;
const HEADER_BOTTOM_PADDING: f32 = 14.0;
const PATH_BAR_HEIGHT: f32 = 44.0;
const MAP_MARGIN: f32 = 12.0;
const PANEL_WIDTH: f32 = 372.0;
const NARROW_WINDOW: f32 = 1000.0;
const NARROW_MAP_SHARE: f32 = 1.15 / 2.15;

const FREE: TextStyle = TextStyle::new(46.0, 800.0).tracked(-0.03);
const FREE_LABEL: TextStyle = TextStyle::new(20.0, 600.0).tracked(-0.01);
const BODY: TextStyle = TextStyle::new(14.0, 400.0);
const BODY_STRONG: TextStyle = TextStyle::new(14.0, 600.0);
const BUTTON: TextStyle = TextStyle::new(14.0, 700.0);
const LEGEND_LABEL: TextStyle = TextStyle::new(13.0, 400.0);
const LEGEND_AMOUNT: TextStyle = TextStyle::new(13.0, 600.0);
const PATH_PARENT: TextStyle = TextStyle::new(14.0, 500.0);
const PATH_CURRENT: TextStyle = TextStyle::new(14.0, 700.0);

struct KindTotal {
    kind: Kind,
    label: &'static str,
    bytes: u64,
}

pub struct App {
    tree: Tree,
    map: Map,
    stripes: Stripes,
    totals: Vec<KindTotal>,
    reclaimable: u64,
}

impl App {
    pub fn new(ctx: &Context) -> Self {
        ctx.set_theme(egui::Theme::Dark);
        text::install_font(ctx);
        let tree = sample::tree();
        let focus = tree.find(START_FOLDER).unwrap_or(tree.root());
        let totals = LEGEND
            .into_iter()
            .map(|(kind, label)| KindTotal {
                kind,
                label,
                bytes: tree
                    .items()
                    .filter(|item| item.kind == kind)
                    .map(|item| item.bytes)
                    .sum(),
            })
            .collect();
        let reclaimable = tree
            .items()
            .filter(|item| item.reclaimable)
            .map(|item| item.bytes)
            .sum();
        Self {
            map: Map::new(focus),
            stripes: Stripes::new(ctx),
            tree,
            totals,
            reclaimable,
        }
    }

    pub fn zoom_to(&mut self, path: &str, now: f64) {
        if let Some(node) = self.tree.find(path) {
            self.map.zoom(&self.tree, node, now);
        }
    }

    pub fn open_folder(&self) -> &str {
        &self.tree.node(self.map.focus()).path
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        let window = ui.max_rect();
        let header_bottom = self.header(ui, window);
        ui.painter().hline(
            window.x_range(),
            header_bottom + 0.5,
            Stroke::new(1.0, LINE),
        );
        let body = window.with_min_y(header_bottom + 1.0);
        let divider = Stroke::new(1.0, LINE);
        let (column, right_margin) = if window.width() < NARROW_WINDOW {
            let panel_top = body.top() + body.height() * NARROW_MAP_SHARE;
            ui.painter().hline(body.x_range(), panel_top + 0.5, divider);
            (body.with_max_y(panel_top), SIDE)
        } else {
            let panel_left = body.right() - PANEL_WIDTH;
            ui.painter()
                .vline(panel_left + 0.5, body.y_range(), divider);
            (body.with_max_x(panel_left), MAP_MARGIN)
        };

        let path_target = self.path_bar(ui, column);
        let stage = Rect::from_min_max(
            pos2(column.left() + SIDE, column.top() + PATH_BAR_HEIGHT),
            column.max - vec2(right_margin, MAP_MARGIN),
        );
        let map_target = self.map.show(ui, &self.tree, &self.stripes, stage);
        let target = path_target
            .or(map_target)
            .or_else(|| self.parent_requested(ui));
        if let Some(node) = target {
            let now = ui.input(|input| input.time);
            self.map.zoom(&self.tree, node, now);
            ui.ctx().request_repaint();
        }
    }

    fn parent_requested(&self, ui: &Ui) -> Option<NodeId> {
        ui.input(|input| input.key_pressed(Key::Backspace) || input.key_pressed(Key::Escape))
            .then(|| self.tree.node(self.map.focus()).parent)
            .flatten()
    }

    fn header(&self, ui: &Ui, window: Rect) -> f32 {
        let painter = ui.painter();
        let left = window.left() + SIDE;
        let right = window.right() - SIDE;
        let used = self.tree.node(self.tree.root()).bytes;
        let free = sample::DISK_BYTES.saturating_sub(used);

        let baseline = FREE.baseline_in_line(TOP_ROW.top(), TOP_ROW.height());
        let mut x = write(
            painter,
            left,
            baseline,
            &format::whole_gigabytes(free),
            FREE,
            INK,
        );
        x = write(painter, x + 8.0, baseline, "free", FREE_LABEL, INK) + 28.0;
        let line = 18.9;
        let second = TOP_ROW.bottom() - line;
        let first = BODY_STRONG.baseline_in_line(second - line, line);
        let used_label = format!("{} used", format::size(used));
        write(painter, x, first, &used_label, BODY_STRONG, INK);
        let total_label = format!("of {}", format::whole_gigabytes(sample::DISK_BYTES));
        let second = BODY.baseline_in_line(second, line);
        write(painter, x, second, &total_label, BODY, MID);

        let cleanup = text::measure(painter, "Cleanup list is empty", BUTTON);
        let button = Rect::from_min_max(
            pos2(right - cleanup.size().x - 32.0, TOP_ROW.bottom() - 39.6),
            pos2(right, TOP_ROW.bottom()),
        );
        painter.rect_filled(button, 0.0, SURFACE);
        let button_baseline = BUTTON.baseline_in_line(button.top() + 10.0, LINE_HEIGHT);
        text::draw(painter, button.left() + 16.0, button_baseline, cleanup, MID);
        let status = text::measure(painter, "Sample data", BODY);
        let status_left = button.left() - 28.0 - status.size().x;
        let status_baseline = BODY.baseline_in_line(TOP_ROW.bottom() - 27.6, LINE_HEIGHT);
        text::draw(painter, status_left, status_baseline, status, MID);

        self.capacity_bar(painter, left, right);
        self.legend(painter, left, right) + HEADER_BOTTOM_PADDING
    }

    fn capacity_bar(&self, painter: &Painter, left: f32, right: f32) {
        let segment = |from: f32, to: f32| {
            Rect::from_min_max(
                pos2(from, CAPACITY_TOP),
                pos2(to, CAPACITY_TOP + CAPACITY_HEIGHT),
            )
        };
        let mut x = left;
        for total in &self.totals {
            let share = total.bytes as f32 / sample::DISK_BYTES as f32;
            let width = (share * (right - left)).max(3.0);
            painter.rect_filled(segment(x, x + width), 0.0, kind_color(total.kind));
            x += width + 2.0;
        }
        painter.rect(
            segment(x, right),
            0.0,
            SURFACE,
            Stroke::new(1.0, LINE),
            StrokeKind::Inside,
        );
    }

    fn legend(&self, painter: &Painter, left: f32, right: f32) -> f32 {
        let entries = self
            .totals
            .iter()
            .map(|total| (Some(total.kind), total.label, total.bytes))
            .chain([(None, "Safe to reclaim", self.reclaimable)]);
        let mut x = left;
        let mut top = LEGEND_TOP;
        for (kind, label, bytes) in entries {
            let label = text::measure(painter, label, LEGEND_LABEL);
            let amount = text::measure(painter, &format::size(bytes), LEGEND_AMOUNT);
            let width = 17.0 + label.size().x + 5.0 + amount.size().x;
            if x > left && x + width > right {
                x = left;
                top += LEGEND_LINE + LEGEND_ROW_GAP;
            }
            let swatch = Rect::from_min_size(pos2(x, top + 3.0), vec2(10.0, 10.0));
            match kind {
                Some(kind) => {
                    painter.rect_filled(swatch, 0.0, kind_color(kind));
                }
                None => self.stripes.draw_swatch(painter, swatch.round()),
            }
            let baseline = LEGEND_LABEL.baseline_in_line(top, LEGEND_LINE);
            let amount_left = x + 17.0 + label.size().x + 5.0;
            text::draw(painter, x + 17.0, baseline, label, MID);
            text::draw(painter, amount_left, baseline, amount, INK);
            x += width + 20.0;
        }
        top + LEGEND_LINE
    }

    fn path_bar(&self, ui: &Ui, column: Rect) -> Option<NodeId> {
        let bar = column.with_max_y(column.top() + PATH_BAR_HEIGHT);
        let painter = ui.painter_at(bar);
        let focus = self.map.focus();
        let top = bar.center().y - LINE_HEIGHT / 2.0;
        let baseline = PATH_PARENT.baseline_in_line(top, LINE_HEIGHT);
        let mut x = bar.left() + SIDE - 7.0;
        let mut target = None;
        for (position, id) in self.tree.ancestry(focus).into_iter().enumerate() {
            if position > 0 {
                x = write(&painter, x + 2.0, baseline, "/", BODY, MID) + 2.0;
            }
            let node = self.tree.node(id);
            let name = if node.parent.is_none() {
                "Whole disk"
            } else {
                &node.name
            };
            let style = if id == focus {
                PATH_CURRENT
            } else {
                PATH_PARENT
            };
            let label = text::measure(&painter, name, style);
            let button = Rect::from_min_max(
                pos2(x, top - 4.0),
                pos2(x + label.size().x + 14.0, top + LINE_HEIGHT + 4.0),
            );
            let response = ui.interact(button, Id::unique(("path", &node.path)), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            let highlighted = id == focus || response.hovered();
            text::draw(
                &painter,
                x + 7.0,
                baseline,
                label,
                if highlighted { INK } else { MID },
            );
            if response.has_focus() {
                painter.rect_stroke(button, 0.0, Stroke::new(2.0, INK), StrokeKind::Inside);
            }
            if response.clicked() {
                target = Some(id);
            }
            x = button.right();
        }
        target
    }
}

fn write(
    painter: &Painter,
    x: f32,
    baseline: f32,
    content: &str,
    style: TextStyle,
    color: Color32,
) -> f32 {
    let galley = text::measure(painter, content, style);
    let right = x + galley.size().x + style.trailing_space();
    text::draw(painter, x, baseline, galley, color);
    right
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BACKGROUND))
            .show(ui, |ui| self.draw(ui));
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BACKGROUND.to_normalized_gamma_f32()
    }
}
