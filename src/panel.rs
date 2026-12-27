use eframe::egui::{
    CursorIcon, Id, Rect, Response, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder,
    WidgetInfo, accesskit::Live, pos2, style::ScrollStyle, vec2,
};

use crate::{
    format,
    layout::Undrawn,
    map::Request,
    text::{self, TextStyle},
    theme::{HOVER, INK, LINE, MID, RED, SURFACE, kind_color},
    tree::{NodeId, Tree},
};

const LISTED_ITEMS: usize = 14;
const TAB_HEIGHT: f32 = 44.0;
const TABS: f32 = 4.0;
const SIDE: f32 = 20.0;
const LIST_PADDING: f32 = 16.0;
const TITLE_HEIGHT: f32 = 28.6;
const SUBTITLE_TOP: f32 = TITLE_HEIGHT + 4.0;
const ROWS_TOP: f32 = SUBTITLE_TOP + LINE_HEIGHT + 12.0;
const LINE_HEIGHT: f32 = 19.6;
const SMALL_LINE_HEIGHT: f32 = 17.5;
const ROW_PADDING: f32 = 9.0;
const ROW_HEIGHT: f32 = 65.1;
const SHARE_BAR_HEIGHT: f32 = 3.0;
const COLUMN_GAP: f32 = 12.0;
const DETAIL_RULE: f32 = 2.0;
const DETAIL_GAP: f32 = 4.0;
const DETAIL_NAME_HEIGHT: f32 = 23.8;

const TAB: TextStyle = TextStyle::new(14.0, 600.0);
const TITLE: TextStyle = TextStyle::new(26.0, 800.0).tracked(-0.02);
const BODY: TextStyle = TextStyle::new(14.0, 400.0);
const STRONG: TextStyle = TextStyle::new(14.0, 600.0);
const SMALL: TextStyle = TextStyle::new(12.5, 400.0);
const DETAIL_NAME: TextStyle = TextStyle::new(17.0, 700.0).tracked(-0.01);

#[derive(Default)]
pub struct Panel {
    largest: Vec<NodeId>,
    follows_focus: bool,
}

pub struct View<'a> {
    pub tree: &'a Tree,
    pub open: NodeId,
    pub selected: Option<NodeId>,
    pub selected_is_drawn: bool,
    pub undrawn: Undrawn,
    pub is_animated: bool,
    pub is_narrow: bool,
}

#[derive(Default)]
pub struct Reaction {
    pub hovered: Option<NodeId>,
    pub focused: Option<NodeId>,
    pub request: Option<Request>,
}

impl Panel {
    pub fn list(&mut self, tree: &Tree, open: NodeId) {
        self.largest = if tree.node(open).bytes == 0 {
            Vec::new()
        } else {
            tree.largest_items(open, LISTED_ITEMS)
        };
    }

    pub fn follow_focus(&mut self) {
        self.follows_focus = true;
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, area: Rect) -> Reaction {
        let tabs = area.with_max_y(area.top() + TAB_HEIGHT);
        show_tabs(ui, tabs);
        let detail_top = show_detail(ui, view, area.with_min_y(tabs.bottom()));
        let list = Rect::from_min_max(tabs.left_bottom(), pos2(area.right(), detail_top));
        let reaction = self.show_list(ui, view, list);
        self.follows_focus = false;
        reaction
    }

    fn show_list(&self, ui: &mut Ui, view: &View, area: Rect) -> Reaction {
        let builder = UiBuilder::new().max_rect(area).id_salt("list");
        ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(area.intersect(ui.clip_rect()));
            style_scroll_bar(ui);
            ScrollArea::vertical()
                .id_salt(view.tree.path(view.open))
                .auto_shrink(false)
                .animated(view.is_animated)
                .show(ui, |ui| self.show_rows(ui, view, area.width()))
                .inner
        })
        .inner
    }

    fn show_rows(&self, ui: &mut Ui, view: &View, width: f32) -> Reaction {
        let tree = view.tree;
        let height = LIST_PADDING * 2.0 + ROWS_TOP + ROW_HEIGHT * self.largest.len() as f32;
        let (space, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let content = space.shrink2(vec2(SIDE, LIST_PADDING));
        let painter = ui.painter();
        let baseline = TITLE.baseline_in_line(content.top(), TITLE_HEIGHT);
        let title = text::measure(painter, "Biggest items", TITLE);
        text::draw(painter, content.left(), baseline, title, INK);

        let open = tree.node(view.open);
        let subtitle = if self.largest.is_empty() {
            "Nothing measured here yet".to_owned()
        } else {
            let place = match open.parent {
                None => "the whole disk",
                Some(_) => tree.name(view.open),
            };
            format!("In {place}, {}", format::size(open.bytes))
        };
        let baseline = BODY.baseline_in_line(content.top() + SUBTITLE_TOP, LINE_HEIGHT);
        if let Some(subtitle) = text::fit(painter, &subtitle, BODY, content.width()) {
            text::draw(painter, content.left(), baseline, subtitle, MID);
        }

        let mut reaction = Reaction::default();
        let most = self.largest.first().map_or(1, |&id| tree.node(id).bytes);
        for (position, &item) in self.largest.iter().enumerate() {
            let top = content.top() + ROWS_TOP + ROW_HEIGHT * position as f32;
            let row = Rect::from_min_size(pos2(space.left(), top), vec2(width, ROW_HEIGHT));
            let share = tree.node(item).bytes as f32 / most.max(1) as f32;
            let response = show_row(ui, view, item, share, row);
            if response.gained_focus() || self.follows_focus && response.has_focus() {
                response.scroll_to_me(None);
            }
            if response.hovered() {
                reaction.hovered = Some(item);
            }
            if response.has_focus() {
                reaction.focused = Some(item);
            }
            if response.clicked() {
                reaction.request = Some(Request::Reveal(item));
            }
        }
        reaction
    }
}

fn style_scroll_bar(ui: &mut Ui) {
    let style = ui.style_mut();
    style.spacing.scroll = ScrollStyle {
        bar_width: 6.0,
        floating_width: 6.0,
        floating_allocated_width: 0.0,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.0,
        interact_handle_opacity: 1.0,
        ..ScrollStyle::thin()
    };
    style.spacing.scroll.fade.strength = 0.0;
    let widgets = &mut style.visuals.widgets;
    for widget in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        widget.bg_fill = LINE;
        widget.corner_radius = 0.0.into();
    }
}

fn show_tabs(ui: &Ui, area: Rect) {
    let painter = ui.painter_at(area);
    let rule = area.with_min_y(area.bottom() - 1.0);
    painter.rect_filled(rule, 0.0, LINE);
    let tab = area.with_max_x(area.left() + area.width() / TABS);
    painter.rect_filled(tab.with_min_y(tab.bottom() - 2.0), 0.0, RED);
    let label = text::measure(&painter, "Largest", TAB);
    let baseline = TAB.baseline_in_line(tab.center().y - 0.5 - LINE_HEIGHT / 2.0, LINE_HEIGHT);
    let left = tab.center().x - label.size().x / 2.0;
    text::draw(&painter, left, baseline, label, INK);
}

fn show_row(ui: &Ui, view: &View, item: NodeId, share: f32, row: Rect) -> Response {
    let tree = view.tree;
    let node = tree.node(item);
    let name = tree.title(item);
    let amount = format::size(node.bytes);
    let folder = node
        .parent
        .map_or_else(String::new, |parent| tree.path(parent));
    let is_selected = view.selected == Some(item);

    let response = ui.interact(
        row,
        Id::unique(("largest", tree.path(item))),
        Sense::click(),
    );
    response.widget_info(|| {
        let label = format!("{name}, {amount}, in {folder}");
        WidgetInfo::selected(Role::Button, true, is_selected, label)
    });
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let painter = ui.painter();
    if response.hovered() || is_selected {
        painter.rect_filled(row, 0.0, HOVER);
    }
    let content = row.shrink2(vec2(SIDE, 0.0));
    let first = STRONG.baseline_in_line(row.top() + ROW_PADDING, LINE_HEIGHT);
    let amount = text::measure(painter, &amount, STRONG);
    let room = content.width() - amount.size().x - COLUMN_GAP;
    let amount_left = content.right() - amount.size().x;
    text::draw(painter, amount_left, first, amount, INK);
    if let Some(name) = text::fit(painter, name, STRONG, room) {
        text::draw(painter, content.left(), first, name, INK);
    }
    let second_top = row.top() + ROW_PADDING + LINE_HEIGHT;
    let second = SMALL.baseline_in_line(second_top, SMALL_LINE_HEIGHT);
    if let Some(folder) = text::fit_end(painter, &folder, SMALL, content.width()) {
        text::draw(painter, content.left(), second, folder, MID);
    }

    let rule = content.with_min_y(content.bottom() - 1.0);
    painter.rect_filled(rule, 0.0, LINE);
    let bar_bottom = rule.top() - ROW_PADDING;
    let bar = Rect::from_x_y_ranges(
        content.x_range(),
        bar_bottom - SHARE_BAR_HEIGHT..=bar_bottom,
    );
    painter.rect_filled(bar, 0.0, LINE);
    let filled = bar.with_max_x(bar.left() + bar.width() * share.max(0.01));
    painter.rect_filled(filled, 0.0, kind_color(node.kind));
    if response.has_focus() {
        painter.rect_stroke(row, 0.0, Stroke::new(2.0, INK), StrokeKind::Inside);
    }
    response
}

fn show_detail(ui: &Ui, view: &View, area: Rect) -> f32 {
    let tree = view.tree;
    let shown = view.selected.unwrap_or(view.open);
    let node = tree.node(shown);
    let path = tree.path(shown);
    let name = tree.title(shown);
    let on_disk = format::size(node.bytes);
    let listed = format::size(node.listed);
    let mut size = vec![(on_disk.as_str(), STRONG, INK), (" on disk", BODY, MID)];
    if listed != on_disk {
        size.push((", listed as ", BODY, MID));
        size.push((listed.as_str(), STRONG, INK));
    }
    let note = if view.selected.is_some() && !view.selected_is_drawn {
        Some("Too small to draw on the map".to_owned())
    } else {
        view.undrawn.describe()
    };

    let painter = ui.painter();
    let width = area.width() - SIDE * 2.0;
    let mut lines = vec![
        (
            DETAIL_NAME.baseline_in_line(0.0, DETAIL_NAME_HEIGHT),
            text::paragraph(
                painter,
                &[(name, DETAIL_NAME, INK)],
                width,
                DETAIL_NAME_HEIGHT,
                2,
            ),
        ),
        (
            BODY.baseline_in_line(0.0, LINE_HEIGHT),
            text::paragraph(painter, &[(&path, BODY, MID)], width, LINE_HEIGHT, 3),
        ),
        (
            BODY.baseline_in_line(0.0, LINE_HEIGHT),
            text::paragraph(painter, &size, width, LINE_HEIGHT, 2),
        ),
    ];
    if let Some(note) = &note {
        lines.push((
            BODY.baseline_in_line(0.0, LINE_HEIGHT),
            text::paragraph(painter, &[(note, BODY, MID)], width, LINE_HEIGHT, 2),
        ));
    }
    let (above, below) = if view.is_narrow {
        (10.0, 10.0)
    } else {
        (14.0, 18.0)
    };
    let text_height: f32 = lines.iter().map(|(_, line)| line.size().y).sum();
    let gaps = DETAIL_GAP * (lines.len() - 1) as f32;
    let height = DETAIL_RULE + above + text_height + gaps + below;
    let top = (area.bottom() - height).max(area.top()).round();
    let block = area.with_min_y(top);
    let painter = ui.painter_at(block);
    painter.rect_filled(block, 0.0, SURFACE);
    painter.rect_filled(block.with_max_y(top + DETAIL_RULE), 0.0, INK);
    let mut y = top + DETAIL_RULE + above;
    for (baseline, line) in lines {
        let line_height = line.size().y;
        text::draw(&painter, block.left() + SIDE, y + baseline, line, MID);
        y += line_height + DETAIL_GAP;
    }

    let response = ui.interact(block, Id::unique("detail"), Sense::hover());
    response.widget_info(|| {
        let size: String = size.iter().map(|(part, ..)| *part).collect();
        let note = note.as_deref().unwrap_or_default();
        WidgetInfo::labeled(Role::Label, true, format!("{name}, {path}, {size}. {note}"))
    });
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
    top
}
