mod cleaning;

use std::sync::Arc;

use eframe::egui::{
    self, CentralPanel, Color32, Context, CursorIcon, Event, EventFilter, Id, Key, Modifiers,
    Painter, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2,
    vec2,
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
    panel::{Panel, View, style_scroll_bar},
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
const BUTTON_HEIGHT: f32 = 39.6;
const LEGEND_LINE: f32 = 18.2;
const LEGEND_ROW_GAP: f32 = 6.0;
const MAP_MARGIN: f32 = 12.0;
const PANEL_WIDTH: f32 = 372.0;
const NARROW_WINDOW: f32 = 1000.0;
const DIVIDER_HEIGHT: f32 = 16.0;
const MIN_MAP_PANE: f32 = 150.0;
const MIN_LIST_PANE: f32 = 240.0;
const DIVIDER_STEP: f32 = 24.0;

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
    map_share: f32,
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
            map_share: 0.5,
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
        let is_narrow = window.width() < NARROW_WINDOW;
        let (inside, panel) = if is_narrow {
            let (column, panel) = self.stacked_panes(ui, body);
            (column.shrink2(vec2(16.0, 0.0)), panel)
        } else {
            let panel_left = body.right() - PANEL_WIDTH;
            ui.painter()
                .vline(panel_left + 0.5, body.y_range(), Stroke::new(1.0, LINE));
            let panel = body.with_min_x(panel_left + 1.0);
            let inside = Rect::from_min_max(
                pos2(body.left() + SIDE, body.top()),
                pos2(panel_left - MAP_MARGIN, body.bottom() - MAP_MARGIN),
            );
            (inside, panel)
        };
        let path = inside.with_max_y(inside.top() + path_bar::height(is_narrow));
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

    fn stacked_panes(&mut self, ui: &Ui, body: Rect) -> (Rect, Rect) {
        let available = (body.height() - DIVIDER_HEIGHT).max(1.0);
        let min = MIN_MAP_PANE.min(available * 0.4);
        let max = (available - MIN_LIST_PANE).max(min);
        let mut height = (available * self.map_share).clamp(min, max);
        let handle = |height: f32| {
            let top = body.top() + height;
            body.with_min_y(top).with_max_y(top + DIVIDER_HEIGHT)
        };
        let id = Id::unique("divider");
        let response = ui.interact(handle(height), id, Sense::click_and_drag());
        response.widget_info(|| {
            WidgetInfo::slider(
                true,
                (height / available * 100.0) as f64,
                "Map height in percent. Drag or use Up and Down.",
            )
        });
        let mut target = None;
        if response.clicked() || response.dragged() {
            response.request_focus();
        }
        if response.has_focus() {
            let filter = EventFilter {
                vertical_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
            let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
            if pressed(Key::ArrowUp) {
                target = Some(height - DIVIDER_STEP);
            } else if pressed(Key::ArrowDown) {
                target = Some(height + DIVIDER_STEP);
            }
        }
        if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            target = Some(pointer.y - body.top() - DIVIDER_HEIGHT / 2.0);
        }
        if let Some(target) = target {
            height = target.clamp(min, max);
            self.map_share = height / available;
            ui.ctx().request_repaint();
        }
        let area = handle(height);
        let active = response.hovered() || response.dragged();
        if active {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        let painter = ui.painter();
        let center = area.center();
        painter.hline(area.x_range(), center.y, Stroke::new(1.0, LINE));
        let grip = Rect::from_center_size(center, vec2(52.0, 4.0));
        painter.rect_filled(grip, 0.0, if active { INK } else { MID });
        if response.has_focus() {
            painter.rect_stroke(
                grip.expand(4.0),
                0.0,
                Stroke::new(2.0, INK),
                StrokeKind::Inside,
            );
        }
        (body.with_max_y(area.top()), body.with_min_y(area.bottom()))
    }

    fn header(&self, ui: &mut Ui, window: Rect) -> (f32, bool) {
        let painter = ui.painter();
        let narrow = window.width() < NARROW_WINDOW;
        let side = if narrow { 16.0 } else { SIDE };
        let gap = if narrow { 12.0 } else { 28.0 };
        let row_gap = if narrow { 6.0 } else { 12.0 };
        let top = window.top() + if narrow { 8.0 } else { 18.0 };
        let left = window.left() + side;
        let right = window.right() - side;
        let Usage {
            capacity,
            used,
            free,
            ..
        } = self.usage;
        let free_style = if narrow {
            TextStyle::new(34.0, 800.0).tracked(-0.03)
        } else {
            FREE
        };
        let mut bottom = top + if narrow { BUTTON_HEIGHT } else { 43.7 };
        let baseline = free_style.baseline_in_line(top, bottom - top);
        let mut end = if capacity == 0 {
            write(
                painter,
                left,
                baseline,
                "Disk usage pending",
                FREE_LABEL,
                INK,
            )
        } else {
            let amount = write(
                painter,
                left,
                baseline,
                &format::size(free),
                free_style,
                INK,
            );
            write(painter, amount + 8.0, baseline, "free", FREE_LABEL, INK)
        };
        if capacity > 0 {
            let used_label = format!("{} used", format::used_percent(used, capacity));
            let sizes = format!("{} of {}", format::size(used), format::size(capacity));
            let percent = text::measure(painter, &used_label, BODY_STRONG);
            let totals = text::measure(painter, &sizes, BODY);
            let width = percent.size().x.max(totals.size().x);
            let x = if end + gap + width <= right {
                end + gap
            } else {
                bottom += 2.0 * LINE_HEIGHT + row_gap;
                left
            };
            let first = BODY_STRONG.baseline_in_line(bottom - 2.0 * LINE_HEIGHT, LINE_HEIGHT);
            let second = BODY.baseline_in_line(bottom - LINE_HEIGHT, LINE_HEIGHT);
            text::draw(painter, x, first, percent, INK);
            text::draw(painter, x, second, totals, MID);
            end = x + width;
        }

        let review = self.header_button();
        let label = text::measure(painter, &review.label(), BUTTON);
        let status = text::measure(painter, &self.status_text(), BODY);
        let button_width = label.size().x + if narrow { 22.0 } else { 32.0 };
        let button_left = right - button_width;
        if end + gap > button_left {
            bottom += row_gap + BUTTON_HEIGHT;
            end = left - gap;
        }
        let button = Rect::from_min_size(
            pos2(button_left, bottom - BUTTON_HEIGHT),
            vec2(button_width, BUTTON_HEIGHT),
        );
        let is_review_wanted =
            !self.is_reviewing() && show_review_button(ui, &review, button, label);
        let status_left = button_left - gap - status.size().x;
        let (x, y) = if status_left >= end + gap {
            (status_left, button.center().y - LINE_HEIGHT / 2.0)
        } else {
            bottom += row_gap + LINE_HEIGHT;
            (left, bottom - LINE_HEIGHT)
        };
        text::draw(
            painter,
            x,
            BODY.baseline_in_line(y, LINE_HEIGHT),
            status,
            MID,
        );

        let bar = Rect::from_min_size(
            pos2(left, bottom + row_gap),
            vec2(right - left, if narrow { 9.0 } else { 12.0 }),
        );
        self.capacity_bar(painter, bar);
        bottom = self.legend(painter, bar.bottom() + row_gap, left, right);
        let limits = self.limits.as_ref().map(limits_text);
        if self.notice.is_some() || limits.is_some() {
            let top = bottom + row_gap;
            let area =
                Rect::from_min_max(pos2(left, top), pos2(right, top + window.height() * 0.12));
            let builder = UiBuilder::new().max_rect(area).id_salt("notices");
            bottom = ui
                .scope_builder(builder, |ui| {
                    ui.set_clip_rect(area.intersect(ui.clip_rect()));
                    style_scroll_bar(ui);
                    ScrollArea::vertical()
                        .min_scrolled_height(0.0)
                        .show(ui, |ui| {
                            for paragraph in self.notice.iter().chain(&limits) {
                                let galley =
                                    text::wrap(ui.painter(), paragraph, BODY, area.width() - 8.0);
                                let (line, _) =
                                    ui.allocate_exact_size(galley.size(), Sense::hover());
                                ui.painter().galley(line.min, galley, INK);
                            }
                        })
                        .inner_rect
                        .bottom()
                })
                .inner;
        }
        (bottom + if narrow { 8.0 } else { 14.0 }, is_review_wanted)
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
        painter.rect_filled(bar, 0.0, LINE);
        if self.usage.capacity == 0 || bar.width() < 1.0 {
            return;
        }
        let scale = bar.width() / self.usage.capacity as f32;
        let free_width = if self.usage.free == 0 {
            0.0
        } else {
            (self.usage.free as f32 * scale).clamp(1.0, bar.width())
        };
        let free_start = bar.right() - free_width;
        if free_width > 0.0 {
            painter.rect_filled(bar.with_min_x(free_start), 0.0, INK);
        }
        let shown = self.shown.tree.node(self.shown.tree.root()).bytes;
        let used_width = (self.usage.used as f32 * scale).min(free_start - bar.left());
        let scale = scale.min(used_width / shown.max(1) as f32);
        let mut x = bar.left();
        for total in self.totals.iter().filter(|total| total.bytes > 0) {
            let end = x + total.bytes as f32 * scale;
            let gap = ((end - x) * 0.15).min(2.0);
            painter.rect_filled(
                bar.with_min_x(x).with_max_x(end - gap),
                0.0,
                kind_color(total.kind),
            );
            x = end;
        }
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
                (LegendMark::Stripes, "Potentially reclaimable", amount)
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

fn show_review_button(
    ui: &Ui,
    button: &HeaderButton,
    area: Rect,
    label: Arc<egui::Galley>,
) -> bool {
    let is_enabled = !matches!(button, HeaderButton::Nothing);
    let sense = if is_enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(area, Id::unique("review cleanup"), sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, is_enabled, label.text()));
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
    text::draw(
        painter,
        area.center().x - label.size().x / 2.0,
        baseline,
        label,
        color,
    );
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
