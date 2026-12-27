mod cleaning;
mod search;

use std::{path::PathBuf, sync::Arc};

use eframe::egui::{
    self, CentralPanel, Color32, Context, CursorIcon, Event, EventFilter, Id, Key, Modifiers,
    Painter, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2,
    vec2,
};

use self::{
    cleaning::{Cleaning, HeaderButton},
    search::{Search, SearchAction},
};
use crate::{
    button::{self, Button},
    changes::{Changes, Comparison, Highlight},
    cleanup::Home,
    findings::Findings,
    format,
    map::{Map, Request},
    motion::Motion,
    nix::Nix,
    panel::{Panel, View, style_scroll_bar},
    path_bar,
    reclaim::Reclaimable,
    sample,
    scan::{self, Limits, Progress, Scan, Update, Usage},
    stripes::Stripes,
    tabs::{Places, Tab},
    text::{self, TextStyle},
    theme::{self, LEGEND, Palette, kind_color},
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
type StartScan = Box<dyn Fn(Option<Arc<Tree>>) -> Scan>;

enum Overlay {
    Help,
    Search(Search),
}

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
    start_scan: Option<StartScan>,
    scan: Option<Scan>,
    waiting: Option<Update>,
    places: Places,
    overlay: Option<Overlay>,
    return_focus: Option<Id>,
    map: Map,
    panel: Panel,
    map_share: f32,
    motion: Motion,
    theme_file: Option<PathBuf>,
    stripes: Stripes,
    totals: Vec<KindTotal>,
    reclaimable: Reclaimable,
}

#[derive(PartialEq)]
enum Status {
    Sample,
    Scan(Progress),
    Refreshing(Option<f32>),
}

impl Status {
    fn reports<'a>(&self, shown: &'a Findings) -> (&'a Comparison, &'a Nix) {
        if matches!(self, Self::Refreshing(_)) {
            (&Comparison::Pending, &Nix::Pending)
        } else {
            (&shown.comparison, &shown.nix)
        }
    }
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

    pub fn scanning(
        ctx: &Context,
        start: impl Fn(Option<Arc<Tree>>, Notify) -> Scan + 'static,
    ) -> Self {
        let context = ctx.clone();
        let start_scan = move |previous| {
            let repaint = context.clone();
            start(previous, Box::new(move || repaint.request_repaint()))
        };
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
            Some(Box::new(start_scan)),
        )
    }

    fn new(
        ctx: &Context,
        findings: Findings,
        usage: Usage,
        status: Status,
        home: Home,
        start_scan: Option<StartScan>,
    ) -> Self {
        ctx.set_theme(egui::Theme::Dark);
        Palette::default().apply(ctx);
        text::install_font(ctx);
        let places = Places::new(&home.folder.to_string_lossy());
        let findings = Arc::new(findings);
        let mut app = Self {
            map: Map::new(places.resolve(Tab::Largest, &findings.tree).0),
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
            scan: start_scan.as_ref().map(|start| start(None)),
            start_scan,
            waiting: None,
            places,
            overlay: None,
            return_focus: None,
            panel: Panel::default(),
            map_share: 0.5,
            motion: Motion::default(),
            theme_file: None,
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

    pub fn following_theme(mut self, ctx: &Context, file: PathBuf) -> Self {
        self.theme_file = Some(file);
        self.refresh_theme(ctx);
        self
    }

    fn refresh_theme(&mut self, ctx: &Context) {
        let Some(file) = &self.theme_file else {
            return;
        };
        let palette = Palette::published_in(file);
        if palette != theme::palette(ctx) {
            palette.apply(ctx);
            self.stripes = Stripes::new(ctx);
            ctx.request_repaint();
        }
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
        self.notice = update.notice;
        if matches!(self.status, Status::Refreshing(_))
            && let Progress::Scanning { share } = update.progress
        {
            self.status = Status::Refreshing(share);
            return;
        }
        self.limits = update.limits;
        self.saved_day = update.saved_on.map(format::local_day);
        let finished = update.progress == Progress::Finished;
        self.status = Status::Scan(update.progress);
        if finished {
            self.scan = None;
            self.cleaning.history.new_scan();
        } else if Arc::ptr_eq(&self.shown.tree, &update.tree) {
            return;
        }
        self.scanned = Arc::new(Findings {
            tree: update.tree,
            comparison: update.comparison,
            nix: update.nix,
        });
        self.shown = self.scanned.clone();
        self.show_new_tree();
        self.outdate_review();
    }

    fn show_new_tree(&mut self) {
        if let Some(Overlay::Search(search)) = &mut self.overlay {
            search.restart();
        }
        self.count_kinds();
        self.highlight_listed();
        let tree = &self.shown.tree;
        self.cleaning.list.follow(tree);
        if self.is_scanned() {
            self.places.follow(tree);
        }
        let (focus, selected) = self.places.resolve(self.panel.tab(), tree);
        self.map.replace(tree, focus, selected);
        self.panel.list(tree, focus);
    }

    fn changes(&self) -> Option<&Changes> {
        match self.status.reports(&self.shown).0 {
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
            Tab::Nix => match self.status.reports(&self.shown).1 {
                Nix::Found(store) => Some(store.highlight(&self.shown.tree, self.kept_generations)),
                Nix::Pending | Nix::Absent | Nix::Unknown(_) => None,
            },
        };
    }

    fn switch_to(&mut self, tab: Tab, now: f64) {
        self.panel.switch_to(tab);
        self.highlight_listed();
        self.map.kind = None;
        let tree = &self.shown.tree;
        let (folder, selected) = self.places.resolve(tab, tree);
        self.map.zoom(tree, folder, now, !self.motion.is_reduced());
        self.map.select(selected);
        self.panel.list(tree, folder);
        self.panel.follow_focus();
    }

    fn keep_generations(&mut self, kept: usize) {
        self.kept_generations = kept;
        self.highlight_listed();
    }

    fn open(&mut self, node: NodeId, now: f64) {
        self.places
            .remember(self.panel.tab(), &self.shown.tree, node, None);
        let is_animated = !self.motion.is_reduced();
        self.map.zoom(&self.shown.tree, node, now, is_animated);
        self.panel.list(&self.shown.tree, node);
        self.panel.follow_focus();
    }

    fn select(&mut self, node: NodeId) {
        self.places.remember(
            self.panel.tab(),
            &self.shown.tree,
            self.map.focus(),
            Some(node),
        );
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
        let palette = theme::palette(ui.ctx());
        let now = ui.input(|input| input.time);
        self.take_updates(now);
        self.refresh_review(ui.ctx());
        let returned = |event: &Event| matches!(event, Event::WindowFocused(true));
        if ui.input(|input| input.events.iter().any(returned)) {
            self.motion.refresh();
            self.refresh_theme(ui.ctx());
        }
        if self.overlay.is_none() {
            if let Some(id) = self.return_focus.take() {
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            if !self.is_reviewing() && !ui.ctx().text_edit_focused() {
                if ui.input_mut(|input| input.consume_key(Modifiers::CTRL, Key::F)) {
                    self.overlay = Some(Overlay::Search(Search::default()));
                } else if ui.input(|input| {
                    input.key_pressed(Key::Questionmark)
                        || input
                            .events
                            .iter()
                            .any(|event| matches!(event, Event::Text(text) if text == "?"))
                }) {
                    self.overlay = Some(Overlay::Help);
                }
                if self.overlay.is_some() {
                    self.return_focus = ui.memory(|memory| memory.focused());
                }
            }
        }
        if let Some(overlay) = &mut self.overlay {
            match overlay {
                Overlay::Help if !show_help(ui) => return,
                Overlay::Help => (),
                Overlay::Search(search) => match search.show(ui, &self.shown.tree) {
                    SearchAction::Continue => return,
                    SearchAction::Cancel => (),
                    SearchAction::Reveal(node) => {
                        self.panel.switch_to(Tab::Largest);
                        self.highlight = None;
                        self.map.kind = None;
                        self.open(self.shown.tree.node(node).parent.unwrap(), now);
                        self.select(node);
                        self.return_focus = Some(Id::unique("map"));
                    }
                },
            }
            self.overlay = None;
            ui.ctx().request_repaint();
            return;
        }
        let window = ui.max_rect();
        let (header_bottom, is_review_wanted) = self.header(ui, window);
        ui.painter().hline(
            window.x_range(),
            header_bottom + 0.5,
            Stroke::new(1.0, palette.line),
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
            ui.painter().vline(
                panel_left + 0.5,
                body.y_range(),
                Stroke::new(1.0, palette.line),
            );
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
        let (comparison, nix) = self.status.reports(&self.shown);
        let view = View {
            tree: &self.shown.tree,
            comparison,
            reclaimable: &self.reclaimable,
            nix,
            kept_generations: self.kept_generations,
            list: &self.cleaning.list,
            collects: self.cleaning.collects,
            home: &self.home,
            is_limited: self.limits.is_some(),
            is_scanning: matches!(
                self.status,
                Status::Scan(Progress::Scanning { .. }) | Status::Refreshing(_)
            ),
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
        let palette = theme::palette(ui.ctx());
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
        painter.hline(area.x_range(), center.y, Stroke::new(1.0, palette.line));
        let grip = Rect::from_center_size(center, vec2(52.0, 4.0));
        painter.rect_filled(grip, 0.0, if active { palette.ink } else { palette.mid });
        if response.has_focus() {
            painter.rect_stroke(
                grip.expand(4.0),
                0.0,
                Stroke::new(2.0, palette.ink),
                StrokeKind::Inside,
            );
        }
        (body.with_max_y(area.top()), body.with_min_y(area.bottom()))
    }

    fn header(&mut self, ui: &mut Ui, window: Rect) -> (f32, bool) {
        let palette = theme::palette(ui.ctx());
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
                palette.ink,
            )
        } else {
            let amount = write(
                painter,
                left,
                baseline,
                &format::size(free),
                free_style,
                palette.ink,
            );
            write(
                painter,
                amount + 8.0,
                baseline,
                "free",
                FREE_LABEL,
                palette.ink,
            )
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
            text::draw(painter, x, first, percent, palette.ink);
            text::draw(painter, x, second, totals, palette.mid);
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
        let mut refresh = Button::new(Id::unique("refresh"), "Refresh");
        refresh.is_enabled = self.start_scan.is_some()
            && self.is_scanned()
            && !self.is_reviewing()
            && !self.is_cleaning();
        let refresh_width = refresh.size(painter).x;
        let status_width = status.size().x;
        let pair = status_width + 12.0 + refresh_width;
        let status_left = button_left - gap - pair;
        let (x, center) = if status_left >= end + gap {
            (status_left, button.center().y)
        } else {
            bottom += row_gap + button::HEIGHT;
            (left, bottom - button::HEIGHT / 2.0)
        };
        let refresh_x = if x + pair <= right {
            x + status_width + 12.0
        } else {
            bottom += row_gap + button::HEIGHT;
            left
        };
        let refresh_pos = pos2(refresh_x, bottom - button::HEIGHT);
        let requested = refresh.show(ui, refresh_pos);
        let y = center - LINE_HEIGHT / 2.0;
        text::draw(
            painter,
            x,
            BODY.baseline_in_line(y, LINE_HEIGHT),
            status,
            palette.mid,
        );
        if let Status::Scan(Progress::Scanning { share: Some(share) })
        | Status::Refreshing(Some(share)) = self.status
        {
            let track =
                Rect::from_min_size(pos2(x, y + LINE_HEIGHT + 3.0), vec2(status_width, 2.0));
            painter.rect_filled(track, 0.0, palette.line);
            painter.rect_filled(track.with_max_x(x + status_width * share), 0.0, palette.ink);
        }
        if requested
            && refresh.is_enabled
            && !is_review_wanted
            && let Some(start) = &self.start_scan
        {
            self.scan = Some(start(Some(self.shown.tree.clone())));
            self.status = Status::Refreshing(None);
            self.highlight_listed();
            ui.ctx().request_repaint();
        }

        let bar = Rect::from_min_size(
            pos2(left, bottom + row_gap),
            vec2(right - left, if narrow { 9.0 } else { 12.0 }),
        );
        self.capacity_bar(painter, bar);
        bottom = self.legend(ui, bar.bottom() + row_gap, left, right);
        let limits = self.limits.as_ref().map(limits_text);
        if self.notice.is_some() || limits.is_some() {
            let top = bottom + row_gap;
            let area =
                Rect::from_min_max(pos2(left, top), pos2(right, top + window.height() * 0.12));
            let builder = UiBuilder::new().max_rect(area).id_salt("notices");
            let height = ui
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
                                ui.painter().galley(line.min, galley, palette.ink);
                            }
                        })
                        .content_size
                        .y
                })
                .inner;
            bottom = top + height.min(area.height());
        }
        (bottom + if narrow { 8.0 } else { 14.0 }, is_review_wanted)
    }

    fn status_text(&self) -> String {
        let share = match self.status {
            Status::Sample => return "Sample data".to_owned(),
            Status::Refreshing(None) => return "Refreshing".to_owned(),
            Status::Refreshing(Some(share)) => {
                return format!("Refreshing {:.0}%", (share * 100.0).floor());
            }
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
        let palette = theme::palette(painter.ctx());
        painter.rect_filled(bar, 0.0, palette.line);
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
            painter.rect_filled(bar.with_min_x(free_start), 0.0, palette.ink);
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

    fn legend(&mut self, ui: &Ui, mut top: f32, left: f32, right: f32) -> f32 {
        let palette = theme::palette(ui.ctx());
        let painter = ui.painter();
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
                    if !self.is_reviewing() {
                        let area =
                            Rect::from_min_size(pos2(x, top), vec2(width, LEGEND_LINE)).expand(3.0);
                        let response =
                            ui.interact(area, Id::unique(("kind", kind)), Sense::click());
                        let active = self.map.kind == Some(kind);
                        response.widget_info(|| {
                            WidgetInfo::selected(Role::Button, true, active, label.text())
                        });
                        if response.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if active || response.hovered() {
                            let color = if active {
                                kind_color(kind)
                            } else {
                                palette.mid
                            };
                            painter.hline(
                                x..=x + width,
                                area.bottom() - 3.5,
                                Stroke::new(2.0, color),
                            );
                        }
                        if response.has_focus() {
                            painter.rect_stroke(
                                area,
                                0.0,
                                Stroke::new(2.0, palette.ink),
                                StrokeKind::Inside,
                            );
                        }
                        if response.clicked() {
                            self.map.kind = (!active).then_some(kind);
                            ui.ctx().request_repaint();
                        }
                    }
                }
                LegendMark::Stripes => self.stripes.draw_swatch(painter, swatch.round()),
                LegendMark::Unread => {
                    painter.rect_filled(swatch, 0.0, palette.line);
                }
            }
            let baseline = LEGEND_LABEL.baseline_in_line(top, LEGEND_LINE);
            let amount_left = x + 17.0 + label.size().x + 5.0;
            text::draw(painter, x + 17.0, baseline, label, palette.mid);
            text::draw(painter, amount_left, baseline, amount, palette.ink);
            x += width + 20.0;
        }
        top + LEGEND_LINE
    }
}

fn show_help(ui: &mut Ui) -> bool {
    let palette = theme::palette(ui.ctx());
    let area = ui.max_rect().shrink(16.0);
    let width = area.width().min(460.0);
    let left = area.center().x - width / 2.0;
    let top = (area.center().y - 170.0).max(area.top());
    let painter = ui.painter();
    let title = TextStyle::new(22.0, 700.0);
    write(
        painter,
        left,
        title.baseline_in_line(top, 32.0),
        "Keyboard shortcuts",
        title,
        palette.ink,
    );
    let mut y = top + 46.0;
    let key_width = 134.0;
    for (key, action) in [
        ("Arrow keys", "Select a sibling on the map"),
        ("Enter", "Open the selected folder"),
        ("Backspace", "Go up and select the folder you left"),
        ("Space", "Add to or remove from the cleanup list"),
        ("Ctrl+F", "Search files, folders and Nix packages"),
        ("Tab / Shift+Tab", "Move focus between controls"),
        ("?", "Show keyboard shortcuts"),
        ("Escape", "Dismiss search or help, or go up"),
    ] {
        painter.hline(left..=left + width, y, Stroke::new(1.0, palette.line));
        let action = text::wrap(painter, action, BODY, width - key_width);
        let height = action.size().y.max(LINE_HEIGHT) + 14.0;
        let baseline = BODY.baseline_in_line(y + 7.0, LINE_HEIGHT);
        write(painter, left, baseline, key, BODY_STRONG, palette.ink);
        text::draw(painter, left + key_width, baseline, action, palette.mid);
        y += height;
    }
    let close = Button::new(Id::unique("close shortcuts"), "Close");
    ui.memory_mut(|memory| memory.request_focus(close.id));
    let x = left + width - close.size(painter).x;
    close.show(ui, pos2(x, y + 16.0))
        || ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
}

fn show_review_button(
    ui: &Ui,
    button: &HeaderButton,
    area: Rect,
    label: Arc<egui::Galley>,
) -> bool {
    let palette = theme::palette(ui.ctx());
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
        HeaderButton::Nothing => (palette.surface, Stroke::NONE, palette.mid),
        HeaderButton::Trash(_) if is_hovered => {
            (palette.hover, Stroke::new(1.0, palette.line), palette.ink)
        }
        HeaderButton::Trash(_) => (palette.surface, Stroke::new(1.0, palette.line), palette.ink),
        HeaderButton::Cleanup(_) => (palette.red, Stroke::NONE, palette.on_red),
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
        let ring = Stroke::new(2.0, palette.ink);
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
        let palette = theme::palette(ui.ctx());
        CentralPanel::default()
            .frame(egui::Frame::NONE.fill(palette.background))
            .show(ui, |ui| self.draw(ui));
        self.panel.run_file_action(ui.ctx());
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
}
