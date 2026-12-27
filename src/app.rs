mod cleaning;

use std::sync::Arc;

use eframe::egui::{
    self, CentralPanel, Color32, Context, CursorIcon, Event, Id, Painter, Rect, Role, Sense,
    Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};

use self::cleaning::{Cleaning, HeaderButton};
use crate::{
    changes::{Changes, Comparison, Highlight},
    cleanup::Home,
    findings::Findings,
    format,
    map::{Map, Request},
    motion::Motion,
    nix::{Nix, STORE},
    panel::{Panel, View},
    path_bar,
    reclaim::Reclaimable,
    sample,
    scan::{self, Limits, Progress, Scan, Update, Usage},
    stripes::Stripes,
    tabs::Tab,
    text::{self, TextStyle},
    theme::{BACKGROUND, HOVER, INK, LEGEND, LINE, MID, ON_RED, RED, SURFACE, kind_color},
    tree::{Items, Kind, NodeId, Tree},
};

const SAMPLE_HOME: &str = "/home/phagmaier";
const GENERATIONS_KEPT_AT_FIRST: usize = 5;
const SIDE: f32 = 24.0;
const LINE_HEIGHT: f32 = 19.6;
const TOP_ROW: Rect = Rect::from_min_max(pos2(0.0, 18.0), pos2(0.0, 61.7));
const TOP_ROW_GAP: f32 = 12.0;
const BUTTON_HEIGHT: f32 = 39.6;
const HEADER_GAP: f32 = 28.0;
const CAPACITY_HEIGHT: f32 = 12.0;
const LEGEND_GAP: f32 = 12.0;
const LEGEND_LINE: f32 = 18.2;
const LEGEND_ROW_GAP: f32 = 6.0;
const NOTICE_GAP: f32 = 10.0;
const HEADER_BOTTOM_PADDING: f32 = 14.0;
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

type Notify = Box<dyn Fn() + Send + Sync>;

enum LegendMark {
    Kind(Kind),
    Stripes,
    Unread,
}

struct KindTotal {
    kind: Kind,
    label: &'static str,
    bytes: u64,
}

pub struct App {
    scanned: Arc<Findings>,
    shown: Arc<Findings>,
    home: Arc<Home>,
    cleaning: Cleaning,
    usage: Usage,
    status: Status,
    saved_day: Option<String>,
    limits: Option<Limits>,
    notice: Option<String>,
    kept_generations: usize,
    highlight: Option<Highlight>,
    scan: Option<Scan>,
    waiting: Option<Update>,
    place: String,
    selection: Option<String>,
    map: Map,
    panel: Panel,
    motion: Motion,
    stripes: Stripes,
    totals: Vec<KindTotal>,
    reclaimable: Reclaimable,
}

#[derive(PartialEq)]
enum Status {
    Sample,
    Scan(Progress),
}

impl App {
    pub fn sample(ctx: &Context) -> Self {
        let tree = sample::tree();
        let usage = sample::usage(&tree);
        let findings = Findings {
            comparison: Comparison::Found(sample::changes(&tree)),
            nix: Nix::Found(sample::nix(&tree)),
            tree: Arc::new(tree),
        };
        let home = Home::at(SAMPLE_HOME.into());
        Self::new(ctx, findings, usage, Status::Sample, home, None)
    }

    pub fn scanning(ctx: &Context, start: impl FnOnce(Notify) -> Scan) -> Self {
        let repaint = ctx.clone();
        let scan = start(Box::new(move || repaint.request_repaint()));
        let progress = Progress::Scanning { share: None };
        let nothing = Findings {
            tree: Arc::new(Tree::new(&Items::default(), &[])),
            comparison: Comparison::Pending,
            nix: Nix::Pending,
        };
        Self::new(
            ctx,
            nothing,
            Usage::default(),
            Status::Scan(progress),
            Home::at(scan::home()),
            Some(scan),
        )
    }

    fn new(
        ctx: &Context,
        findings: Findings,
        usage: Usage,
        status: Status,
        home: Home,
        scan: Option<Scan>,
    ) -> Self {
        ctx.set_theme(egui::Theme::Dark);
        text::install_font(ctx);
        let place = home.folder.to_string_lossy().into_owned();
        let findings = Arc::new(findings);
        let mut app = Self {
            map: Map::new(findings.tree.nearest(&place)),
            stripes: Stripes::new(ctx),
            scanned: findings.clone(),
            shown: findings,
            home: Arc::new(home),
            cleaning: Cleaning::default(),
            usage,
            status,
            saved_day: None,
            limits: None,
            notice: None,
            kept_generations: GENERATIONS_KEPT_AT_FIRST,
            highlight: None,
            scan,
            waiting: None,
            place,
            selection: None,
            panel: Panel::default(),
            motion: Motion::default(),
            totals: Vec::new(),
            reclaimable: Reclaimable::default(),
        };
        app.count_kinds();
        app.panel.list(&app.shown.tree, app.map.focus());
        app
    }

    pub fn with_motion(self, motion: Motion) -> Self {
        Self { motion, ..self }
    }

    fn count_kinds(&mut self) {
        let mut totals = LEGEND.map(|(kind, label)| KindTotal {
            kind,
            label,
            bytes: 0,
        });
        self.reclaimable = Reclaimable::in_tree(&self.shown.tree);
        for item in self.shown.tree.items() {
            if let Some(total) = totals.iter_mut().find(|total| total.kind == item.kind) {
                total.bytes += item.bytes;
            }
        }
        self.totals = totals.into();
    }

    fn take_updates(&mut self, now: f64) {
        self.take_answers();
        if self.is_cleaning() {
            return;
        }
        if let Some(update) = self.scan.as_ref().and_then(Scan::latest) {
            self.waiting = Some(update);
        }
        if self.map.is_moving(now) {
            return;
        }
        if let Some(update) = self.waiting.take() {
            self.show_update(update);
        }
    }

    pub fn show_update(&mut self, update: Update) {
        self.usage = update.usage;
        self.limits = update.limits;
        self.notice = update.notice;
        self.saved_day = update.saved_on.map(format::local_day);
        let is_same_tree = Arc::ptr_eq(&self.scanned.tree, &update.tree);
        self.scanned = Arc::new(Findings {
            tree: update.tree,
            comparison: update.comparison,
            nix: update.nix,
        });
        self.shown = self.cleaning.history.applied_to(&self.scanned, &self.home);
        self.status = Status::Scan(update.progress);
        if is_same_tree && Arc::ptr_eq(&self.shown, &self.scanned) {
            self.highlight_listed();
        } else {
            self.show_new_tree();
            self.outdate_review();
        }
    }

    fn show_new_tree(&mut self) {
        self.count_kinds();
        self.highlight_listed();
        let tree = &self.shown.tree;
        self.cleaning.list.follow(tree);
        let focus = tree.nearest(&self.place);
        let selected = self
            .selection
            .as_ref()
            .map(|path| tree.nearest(path))
            .filter(|&node| node != focus && tree.is_inside(node, focus));
        if self.status == Status::Scan(Progress::Finished) {
            self.place = tree.path(focus);
            self.selection = selected.map(|node| tree.path(node));
        }
        self.map.replace(tree, focus, selected);
        self.panel.list(tree, focus);
    }

    fn changes(&self) -> Option<&Changes> {
        match &self.shown.comparison {
            Comparison::Found(changes) => Some(changes),
            Comparison::Pending | Comparison::Missing => None,
        }
    }

    fn highlight_listed(&mut self) {
        self.highlight = match self.panel.tab() {
            Tab::Largest => None,
            Tab::Changed => self
                .changes()
                .map(|changes| changes.highlight(&self.shown.tree)),
            Tab::Reclaim => Some(Highlight::of(&self.shown.tree, self.reclaimable.entries())),
            Tab::Nix => match &self.shown.nix {
                Nix::Found(store) => Some(store.highlight(&self.shown.tree, self.kept_generations)),
                Nix::Pending | Nix::Absent | Nix::Unknown(_) => None,
            },
        };
    }

    fn switch_to(&mut self, tab: Tab, now: f64) {
        self.panel.switch_to(tab);
        self.highlight_listed();
        let focus = self.map.focus();
        let destination = match tab {
            Tab::Largest => None,
            Tab::Changed | Tab::Reclaim => Some(self.shown.tree.root()),
            Tab::Nix => self
                .shown
                .tree
                .find(STORE)
                .filter(|&store| !self.shown.tree.is_inside(focus, store)),
        };
        if let Some(destination) = destination.filter(|&node| node != focus) {
            self.open(destination, now);
        }
    }

    fn keep_generations(&mut self, kept: usize) {
        self.kept_generations = kept;
        self.highlight_listed();
    }

    fn open(&mut self, node: NodeId, now: f64) {
        self.place = self.shown.tree.path(node);
        self.selection = None;
        let is_animated = !self.motion.is_reduced();
        self.map.zoom(&self.shown.tree, node, now, is_animated);
        self.panel.list(&self.shown.tree, node);
        self.panel.follow_focus();
    }

    fn select(&mut self, node: NodeId) {
        self.place = self.shown.tree.path(self.map.focus());
        self.selection = Some(self.shown.tree.path(node));
        self.map.select(Some(node));
    }

    fn fulfil(&mut self, request: Request, now: f64) {
        match request {
            Request::Open(node) => self.open(node, now),
            Request::GoUp => {
                let left = self.map.focus();
                if let Some(parent) = self.shown.tree.node(left).parent {
                    self.open(parent, now);
                    self.select(left);
                }
            }
            Request::Select(node) => self.select(node),
            Request::Toggle(node) => {
                self.cleaning
                    .list
                    .toggle(&self.shown.tree, &self.home, node);
            }
            Request::Reveal(node) if node == self.map.focus() || node == self.shown.tree.root() => {
                self.open(node, now);
            }
            Request::Reveal(node) => {
                if let Some(parent) = self.shown.tree.node(node).parent
                    && !self.map.is_noticeable(node)
                {
                    self.open(parent, now);
                }
                self.select(node);
            }
        }
    }

    pub fn zoom_to(&mut self, path: &str, now: f64) {
        if let Some(node) = self.shown.tree.find(path) {
            self.open(node, now);
        }
    }

    pub fn show_changed(&mut self, now: f64) {
        self.switch_to(Tab::Changed, now);
    }

    pub fn show_reclaim(&mut self, now: f64) {
        self.switch_to(Tab::Reclaim, now);
    }

    pub fn show_nix(&mut self, now: f64) {
        self.switch_to(Tab::Nix, now);
    }

    pub fn reveal(&mut self, path: &str) {
        if let Some(node) = self.shown.tree.find(path) {
            self.fulfil(Request::Reveal(node), 0.0);
        }
    }

    pub fn open_folder(&self) -> String {
        self.shown.tree.path(self.map.focus())
    }

    pub fn selected_item(&self) -> Option<String> {
        self.map.selected().map(|node| self.shown.tree.path(node))
    }

    pub fn is_moving(&self, now: f64) -> bool {
        self.map.is_moving(now)
    }

    pub fn is_scanned(&self) -> bool {
        self.status == Status::Scan(Progress::Finished)
    }

    pub fn shows_saved_scan(&self) -> bool {
        self.saved_day.is_some()
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        let now = ui.input(|input| input.time);
        self.take_updates(now);
        self.refresh_review(ui.ctx());
        let returned = |event: &Event| matches!(event, Event::WindowFocused(true));
        if ui.input(|input| input.events.iter().any(returned)) {
            self.motion.refresh();
        }
        let window = ui.max_rect();
        let (header_bottom, is_review_wanted) = self.header(ui, window);
        ui.painter().hline(
            window.x_range(),
            header_bottom + 0.5,
            Stroke::new(1.0, LINE),
        );
        let body = window.with_min_y(header_bottom + 1.0);
        if self.is_reviewing() {
            self.show_review(ui, body);
            return;
        }
        let divider = Stroke::new(1.0, LINE);
        let is_narrow = window.width() < NARROW_WINDOW;
        let (column, panel, right_margin) = if is_narrow {
            let panel_top = body.top() + body.height() * NARROW_MAP_SHARE;
            ui.painter().hline(body.x_range(), panel_top + 0.5, divider);
            let panel = body.with_min_y(panel_top + 1.0);
            (body.with_max_y(panel_top), panel, SIDE)
        } else {
            let panel_left = body.right() - PANEL_WIDTH;
            ui.painter()
                .vline(panel_left + 0.5, body.y_range(), divider);
            let panel = body.with_min_x(panel_left + 1.0);
            (body.with_max_x(panel_left), panel, MAP_MARGIN)
        };

        let inside = Rect::from_min_max(
            pos2(column.left() + SIDE, column.top()),
            column.max - vec2(right_margin, MAP_MARGIN),
        );
        let path = inside.with_max_y(inside.top() + path_bar::HEIGHT);
        let stage = inside.with_min_y(path.bottom());
        let from_path =
            path_bar::show(ui, &self.shown.tree, self.map.focus(), path).map(Request::Open);
        let from_map = self.map.show(
            ui,
            &self.shown.tree,
            &self.stripes,
            self.highlight.as_ref(),
            &self.cleaning.list,
            stage,
        );
        let selected = self.map.selected();
        let view = View {
            tree: &self.shown.tree,
            comparison: &self.shown.comparison,
            reclaimable: &self.reclaimable,
            nix: &self.shown.nix,
            kept_generations: self.kept_generations,
            list: &self.cleaning.list,
            collects: self.cleaning.collects,
            home: &self.home,
            is_limited: self.limits.is_some(),
            is_scanning: matches!(self.status, Status::Scan(Progress::Scanning { .. })),
            open: self.map.focus(),
            selected,
            selected_is_drawn: selected.is_some_and(|node| self.map.is_drawn(node)),
            undrawn: self
                .map
                .undrawn_inside(selected.unwrap_or(self.map.focus())),
            is_animated: !self.motion.is_reduced(),
            is_narrow,
        };
        let reaction = self.panel.show(ui, &view, panel);
        self.map
            .mark(ui, &self.shown.tree, self.changes(), stage, &reaction);
        if let Some(kept) = reaction.kept_generations {
            self.keep_generations(kept);
            ui.ctx().request_repaint();
        }
        if let Some(tab) = reaction.tab {
            self.switch_to(tab, now);
            ui.ctx().request_repaint();
        }
        if let Some(collects) = reaction.collects {
            self.cleaning.collects = collects;
            ui.ctx().request_repaint();
        }
        if let Some(change) = reaction.list_change {
            self.change_list(change);
            ui.ctx().request_repaint();
        }
        if let Some(request) = from_path.or(from_map).or(reaction.request) {
            self.fulfil(request, now);
            ui.ctx().request_repaint();
        }
        if is_review_wanted {
            self.open_review(ui.ctx());
            ui.ctx().request_repaint();
        }
    }

    fn header(&self, ui: &Ui, window: Rect) -> (f32, bool) {
        let painter = ui.painter();
        let left = window.left() + SIDE;
        let right = window.right() - SIDE;
        let Usage {
            capacity,
            used,
            free,
            ..
        } = self.usage;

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
        let total_label = format!("of {}", format::whole_gigabytes(capacity));
        let second = BODY.baseline_in_line(second, line);
        write(painter, x, second, &total_label, BODY, MID);

        let review = self.header_button();
        let cleanup = text::measure(painter, &review.label(), BUTTON);
        let status = text::measure(painter, &self.status_text(), BODY);
        let button_width = cleanup.size().x + 32.0;
        let status_width = status.size().x;
        let both = status_width + HEADER_GAP + button_width;
        let first_row_right = x + text::measure(painter, &used_label, BODY_STRONG)
            .size()
            .x
            .max(text::measure(painter, &total_label, BODY).size().x);
        let is_wrapped = first_row_right + HEADER_GAP + both > right;
        let is_stacked = is_wrapped && left + both > right;
        let mut row_bottom = TOP_ROW.bottom();
        if is_stacked {
            row_bottom += TOP_ROW_GAP + LINE_HEIGHT;
        }
        let status_bottom = row_bottom;
        if is_wrapped {
            row_bottom += TOP_ROW_GAP + BUTTON_HEIGHT;
        }
        let button_left = if is_stacked {
            left
        } else {
            right - button_width
        };
        let button = Rect::from_min_size(
            pos2(button_left, row_bottom - BUTTON_HEIGHT),
            vec2(button_width, BUTTON_HEIGHT),
        );
        let is_review_wanted = !self.is_reviewing() && show_review_button(ui, &review, button);
        let status_left = if is_wrapped {
            left
        } else {
            button.left() - HEADER_GAP - status_width
        };
        let status_top = if is_stacked {
            status_bottom - LINE_HEIGHT
        } else {
            row_bottom - 27.6
        };
        let status_baseline = BODY.baseline_in_line(status_top, LINE_HEIGHT);
        text::draw(painter, status_left, status_baseline, status, MID);

        let capacity = Rect::from_min_max(
            pos2(left, row_bottom + TOP_ROW_GAP),
            pos2(right, row_bottom + TOP_ROW_GAP + CAPACITY_HEIGHT),
        );
        self.capacity_bar(painter, capacity);
        let mut bottom = self.legend(painter, capacity.bottom() + LEGEND_GAP, left, right);
        let limits = self.limits.as_ref().map(limits_text);
        for paragraph in self.notice.iter().chain(&limits) {
            let galley = text::wrap(painter, paragraph, BODY, right - left);
            let height = galley.size().y;
            painter.galley(pos2(left, bottom + NOTICE_GAP), galley, INK);
            bottom += NOTICE_GAP + height;
        }
        (bottom + HEADER_BOTTOM_PADDING, is_review_wanted)
    }

    fn status_text(&self) -> String {
        let share = match self.status {
            Status::Sample => return "Sample data".to_owned(),
            Status::Scan(Progress::Finished) => return "Up to date".to_owned(),
            Status::Scan(Progress::Scanning { share }) => share,
        };
        let percent = share.map(|share| format!("{:.0}%", (share * 100.0).floor()));
        match (&self.saved_day, percent) {
            (Some(day), Some(percent)) => format!("From {day}, refreshing {percent}"),
            (Some(day), None) => format!("From {day}, refreshing"),
            (None, Some(percent)) => format!("Scanning, {percent}"),
            (None, None) => "Scanning".to_owned(),
        }
    }

    fn capacity_bar(&self, painter: &Painter, bar: Rect) {
        let (left, right) = (bar.left(), bar.right());
        let segment = |from: f32, to: f32| Rect::from_x_y_ranges(from..=to, bar.y_range());
        let shown = self.shown.tree.node(self.shown.tree.root()).bytes;
        let fitted = (self.usage.used as f32 / shown.max(1) as f32).min(1.0);
        let scale = (right - left) / self.usage.capacity.max(1) as f32;
        let mut x = left;
        for total in self.totals.iter().filter(|total| total.bytes > 0) {
            let width = (total.bytes as f32 * fitted * scale).max(3.0);
            painter.rect_filled(segment(x, x + width), 0.0, kind_color(total.kind));
            x += width + 2.0;
        }
        let used_right = left + self.usage.used as f32 * scale;
        if used_right > x + 1.0 {
            painter.rect_filled(segment(x, used_right), 0.0, LINE);
            x = used_right + 2.0;
        }
        painter.rect(
            segment(x, right),
            0.0,
            SURFACE,
            Stroke::new(1.0, LINE),
            StrokeKind::Inside,
        );
    }

    fn legend(&self, painter: &Painter, mut top: f32, left: f32, right: f32) -> f32 {
        let entries = self
            .totals
            .iter()
            .map(|total| {
                (
                    LegendMark::Kind(total.kind),
                    total.label,
                    format::size(total.bytes),
                )
            })
            .chain((self.reclaimable.total > 0).then(|| {
                let amount = format::size(self.reclaimable.total);
                (LegendMark::Stripes, "Safe to reclaim", amount)
            }))
            .chain(
                self.limits
                    .as_ref()
                    .and_then(unreadable_amount)
                    .map(|amount| (LegendMark::Unread, "Unreadable", amount)),
            );
        let mut x = left;
        for (mark, label, amount) in entries {
            let label = text::measure(painter, label, LEGEND_LABEL);
            let amount = text::measure(painter, &amount, LEGEND_AMOUNT);
            let width = 17.0 + label.size().x + 5.0 + amount.size().x;
            if x > left && x + width > right {
                x = left;
                top += LEGEND_LINE + LEGEND_ROW_GAP;
            }
            let swatch = Rect::from_min_size(pos2(x, top + 3.0), vec2(10.0, 10.0));
            match mark {
                LegendMark::Kind(kind) => {
                    painter.rect_filled(swatch, 0.0, kind_color(kind));
                }
                LegendMark::Stripes => self.stripes.draw_swatch(painter, swatch.round()),
                LegendMark::Unread => {
                    painter.rect_filled(swatch, 0.0, LINE);
                }
            }
            let baseline = LEGEND_LABEL.baseline_in_line(top, LEGEND_LINE);
            let amount_left = x + 17.0 + label.size().x + 5.0;
            text::draw(painter, x + 17.0, baseline, label, MID);
            text::draw(painter, amount_left, baseline, amount, INK);
            x += width + 20.0;
        }
        top + LEGEND_LINE
    }
}

fn show_review_button(ui: &Ui, button: &HeaderButton, area: Rect) -> bool {
    let is_enabled = !matches!(button, HeaderButton::Nothing);
    let sense = if is_enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let label = button.label();
    let response = ui.interact(area, Id::unique("review cleanup"), sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, is_enabled, &label));
    let is_hovered = is_enabled && response.hovered();
    if is_hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let (fill, edge, color) = match button {
        HeaderButton::Nothing => (SURFACE, Stroke::NONE, MID),
        HeaderButton::Trash(_) if is_hovered => (HOVER, Stroke::new(1.0, LINE), INK),
        HeaderButton::Trash(_) => (SURFACE, Stroke::new(1.0, LINE), INK),
        HeaderButton::Cleanup(_) => (RED, Stroke::NONE, ON_RED),
    };
    let painter = ui.painter();
    painter.rect(area, 0.0, fill, edge, StrokeKind::Inside);
    let baseline = BUTTON.baseline_in_line(area.top() + 10.0, LINE_HEIGHT);
    let label = text::measure(painter, &label, BUTTON);
    text::draw(painter, area.left() + 16.0, baseline, label, color);
    if response.has_focus() {
        let ring = Stroke::new(2.0, INK);
        painter.rect_stroke(area.expand(4.0), 0.0, ring, StrokeKind::Inside);
    }
    response.clicked()
}

fn unreadable_amount(limits: &Limits) -> Option<String> {
    match (limits.unreadable_bytes, limits.unreadable_folders) {
        (Some(bytes), _) => Some(format!("at least {}", format::size(bytes))),
        (None, 0) => None,
        (None, 1) => Some("1 folder".to_owned()),
        (None, count) => Some(format!("{count} folders")),
    }
}

fn limits_text(limits: &Limits) -> String {
    let unread = match limits.unreadable_folders {
        0 => String::new(),
        1 => " 1 folder couldn't be read.".to_owned(),
        count => format!(" {count} folders couldn't be read."),
    };
    format!(
        "Limited scan. {} Sizes are before compression.{unread}",
        limits.reason
    )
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
