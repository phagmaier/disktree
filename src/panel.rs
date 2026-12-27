use eframe::egui::{
    CursorIcon, Id, Rect, Response, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder,
    WidgetInfo, accesskit::Live, pos2, style::ScrollStyle, vec2,
};

use crate::{
    changes::{Change, Comparison},
    format,
    layout::Undrawn,
    map::Request,
    reclaim::{Group, Reclaim, Reclaimable, Section},
    tabs::{self, Tab},
    text::{self, TextStyle},
    theme::{HOVER, INK, LINE, MID, SURFACE, kind_color},
    tree::{Kind, NodeId, Tree},
};

const LISTED_ITEMS: usize = 14;
const LISTED_PER_GROUP: usize = 12;
const TAB_HEIGHT: f32 = 44.0;
const SIDE: f32 = 20.0;
const LIST_PADDING: f32 = 16.0;
const TITLE_HEIGHT: f32 = 28.6;
const SUBTITLE_TOP: f32 = TITLE_HEIGHT + 4.0;
const LINE_HEIGHT: f32 = 19.6;
const SMALL_LINE_HEIGHT: f32 = 17.5;
const ROW_PADDING: f32 = 9.0;
const ROW_HEIGHT: f32 = 65.1;
const SHARE_BAR_HEIGHT: f32 = 3.0;
const COLUMN_GAP: f32 = 12.0;
const WORD_GAP: f32 = 3.0;
const HEADING_HEIGHT: f32 = 18.2;
const HEADING_ABOVE: f32 = 20.0;
const HEADING_GAP: f32 = 4.0;
const LIST_GAP: f32 = 12.0;
const DETAIL_RULE: f32 = 2.0;
const DETAIL_GAP: f32 = 4.0;
const DETAIL_NAME_HEIGHT: f32 = 23.8;

const TITLE: TextStyle = TextStyle::new(26.0, 800.0).tracked(-0.02);
const BODY: TextStyle = TextStyle::new(14.0, 400.0);
const STRONG: TextStyle = TextStyle::new(14.0, 600.0);
const HEADING: TextStyle = TextStyle::new(13.0, 700.0);
const SMALL: TextStyle = TextStyle::new(12.5, 400.0);
const DETAIL_NAME: TextStyle = TextStyle::new(17.0, 700.0).tracked(-0.01);

#[derive(Default)]
pub struct Panel {
    tab: Tab,
    largest: Vec<NodeId>,
    follows_focus: bool,
}

pub struct View<'a> {
    pub tree: &'a Tree,
    pub comparison: &'a Comparison,
    pub reclaimable: &'a Reclaimable,
    pub is_limited: bool,
    pub is_scanning: bool,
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
    pub tab: Option<Tab>,
}

struct Listing {
    title: String,
    subtitle: String,
    parts: Vec<Part>,
}

struct Part {
    heading: Option<(String, &'static str)>,
    rows: Vec<Row>,
    footer: Option<String>,
}

enum Caption {
    Place {
        relation: Option<&'static str>,
        folder: String,
    },
    Cost(&'static str),
}

struct Row {
    id: Id,
    node: NodeId,
    is_on_map: bool,
    name: String,
    amount: String,
    caption: Caption,
    weight: u64,
    kind: Kind,
}

impl Panel {
    pub fn list(&mut self, tree: &Tree, open: NodeId) {
        self.largest = if tree.node(open).bytes == 0 {
            Vec::new()
        } else {
            tree.largest_items(open, LISTED_ITEMS)
        };
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn switch_to(&mut self, tab: Tab) {
        self.tab = tab;
    }

    pub fn follow_focus(&mut self) {
        self.follows_focus = true;
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, area: Rect) -> Reaction {
        let tabs = area.with_max_y(area.top() + TAB_HEIGHT);
        let chosen_tab = tabs::show(ui, self.tab, tabs);
        let detail_top = show_detail(ui, view, area.with_min_y(tabs.bottom()));
        let list = Rect::from_min_max(tabs.left_bottom(), pos2(area.right(), detail_top));
        let reaction = self.show_list(ui, view, list);
        self.follows_focus = false;
        Reaction {
            tab: chosen_tab,
            ..reaction
        }
    }

    fn show_list(&self, ui: &mut Ui, view: &View, area: Rect) -> Reaction {
        let builder = UiBuilder::new().max_rect(area).id_salt("list");
        let scroll_place = match self.tab {
            Tab::Largest => view.tree.path(view.open),
            Tab::Changed | Tab::Reclaim => String::new(),
        };
        ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(area.intersect(ui.clip_rect()));
            style_scroll_bar(ui);
            ScrollArea::vertical()
                .id_salt((self.tab, scroll_place))
                .auto_shrink(false)
                .animated(view.is_animated)
                .show(ui, |ui| self.show_rows(ui, view, area.width()))
                .inner
        })
        .inner
    }

    fn show_rows(&self, ui: &mut Ui, view: &View, width: f32) -> Reaction {
        let Listing {
            title,
            subtitle,
            parts,
        } = match self.tab {
            Tab::Largest => self.largest_items(view),
            Tab::Changed => changed_items(view),
            Tab::Reclaim => reclaimable_items(view),
        };
        let text_width = width - SIDE * 2.0;
        let paragraph = |ui: &Ui, text: &str, most_rows| {
            let parts = [(text, BODY, MID)];
            text::paragraph(ui.painter(), &parts, text_width, LINE_HEIGHT, most_rows)
        };
        let is_empty = parts.iter().all(|part| part.rows.is_empty());
        let subtitle = paragraph(ui, &subtitle, if is_empty { 4 } else { 1 });
        let mut bottom = SUBTITLE_TOP + subtitle.size().y;
        let parts: Vec<_> = parts
            .into_iter()
            .map(|part| {
                let heading = part.heading.map(|(title, note)| {
                    let top = bottom + HEADING_ABOVE;
                    let title = text::measure(ui.painter(), &title, HEADING);
                    let note = paragraph(ui, note, 1);
                    bottom = top + HEADING_HEIGHT + HEADING_GAP + note.size().y + HEADING_GAP;
                    (top, title, note)
                });
                if heading.is_none() {
                    bottom += LIST_GAP;
                }
                let rows_top = bottom;
                bottom += ROW_HEIGHT * part.rows.len() as f32;
                let footer = part.footer.map(|footer| {
                    let footer = paragraph(ui, &footer, 2);
                    let top = bottom + LIST_GAP;
                    bottom = top + footer.size().y;
                    (top, footer)
                });
                (heading, rows_top, part.rows, footer)
            })
            .collect();
        let height = LIST_PADDING * 2.0 + bottom;
        let (space, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let content = space.shrink2(vec2(SIDE, LIST_PADDING));
        let painter = ui.painter();
        let write = |style: TextStyle, top: f32, line_height, galley, color| {
            let baseline = style.baseline_in_line(content.top() + top, line_height);
            text::draw(painter, content.left(), baseline, galley, color);
        };
        let title = text::measure(painter, &title, TITLE);
        write(TITLE, 0.0, TITLE_HEIGHT, title, INK);
        write(BODY, SUBTITLE_TOP, LINE_HEIGHT, subtitle, MID);

        let mut reaction = Reaction::default();
        let weights = parts.iter().flat_map(|(_, _, rows, _)| rows);
        let most = weights.map(|row| row.weight).max().unwrap_or(1).max(1);
        for (heading, rows_top, rows, footer) in parts {
            if let Some((top, title, note)) = heading {
                write(HEADING, top, HEADING_HEIGHT, title, INK);
                let note_top = top + HEADING_HEIGHT + HEADING_GAP;
                write(BODY, note_top, LINE_HEIGHT, note, MID);
            }
            if let Some((top, footer)) = footer {
                write(BODY, top, LINE_HEIGHT, footer, MID);
            }
            for (position, row) in rows.iter().enumerate() {
                let top = content.top() + rows_top + ROW_HEIGHT * position as f32;
                let area = Rect::from_min_size(pos2(space.left(), top), vec2(width, ROW_HEIGHT));
                let is_selected = row.is_on_map && view.selected == Some(row.node);
                let share = row.weight as f32 / most as f32;
                let response = show_row(ui, row, share, is_selected, area);
                if response.gained_focus() || self.follows_focus && response.has_focus() {
                    response.scroll_to_me(None);
                }
                if response.hovered() {
                    reaction.hovered = Some(row.node);
                }
                if response.has_focus() {
                    reaction.focused = Some(row.node);
                }
                if response.clicked() {
                    reaction.request = Some(Request::Reveal(row.node));
                }
            }
        }
        reaction
    }

    fn largest_items(&self, view: &View) -> Listing {
        let tree = view.tree;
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
        let row = |&item: &NodeId| {
            let node = tree.node(item);
            Row {
                id: Id::unique(("largest", tree.path(item))),
                node: item,
                is_on_map: true,
                name: tree.title(item).to_owned(),
                amount: format::size(node.bytes),
                caption: Caption::Place {
                    relation: None,
                    folder: node
                        .parent
                        .map_or_else(String::new, |parent| tree.path(parent)),
                },
                weight: node.bytes,
                kind: node.kind,
            }
        };
        Listing {
            title: "Biggest items".to_owned(),
            subtitle,
            parts: vec![Part {
                heading: None,
                rows: self.largest.iter().map(row).collect(),
                footer: None,
            }],
        }
    }
}

fn changed_items(view: &View) -> Listing {
    let empty = |subtitle: &str| Listing {
        title: "Changed".to_owned(),
        subtitle: subtitle.to_owned(),
        parts: Vec::new(),
    };
    let changes = match view.comparison {
        Comparison::Pending => return empty("Ready when this scan finishes."),
        Comparison::Missing if view.is_limited => {
            return empty(
                "Nothing to compare with yet. \
                 This needs another limited scan that is at least a day old.",
            );
        }
        Comparison::Missing => {
            return empty(
                "Nothing to compare with yet. \
                 This needs a full scan that is at least a day old.",
            );
        }
        Comparison::Found(changes) => changes,
    };
    let row = |change: &Change| {
        let relation = change.relation();
        Row {
            id: Id::unique(("changed", relation, &change.folder, &change.name)),
            node: change.nearest,
            is_on_map: !change.is_deleted(),
            name: change.name.clone(),
            amount: change.size.describe(),
            caption: Caption::Place {
                relation: Some(relation),
                folder: change.folder.clone(),
            },
            weight: change.size.amount(),
            kind: change.kind,
        }
    };
    let unlisted = changes.unlisted.describe();
    Listing {
        title: if changes.listed.is_empty() {
            "No changes".to_owned()
        } else {
            changes.total.describe()
        },
        subtitle: format!("Since the scan from {}", format::local_day(changes.since)),
        parts: vec![Part {
            heading: None,
            rows: changes.listed.iter().map(row).collect(),
            footer: match changes.unlisted_count {
                0 => None,
                1 => Some(format!("And 1 smaller change, {unlisted}")),
                count => Some(format!("And {count} smaller changes, {unlisted} in total")),
            },
        }],
    }
}

fn reclaimable_items(view: &View) -> Listing {
    let Reclaimable { total, sections } = view.reclaimable;
    if sections.is_empty() {
        let (title, subtitle) = if view.is_scanning {
            ("Reclaim", "Nothing found yet. This scan is still running.")
        } else {
            (
                "Nothing to reclaim",
                "No build folders, caches or trash were found.",
            )
        };
        return Listing {
            title: title.to_owned(),
            subtitle: subtitle.to_owned(),
            parts: Vec::new(),
        };
    }
    Listing {
        title: format::size(*total),
        subtitle: "Can go without losing your own files".to_owned(),
        parts: sections
            .iter()
            .map(|section| reclaimable_group(view.tree, section))
            .collect(),
    }
}

fn reclaimable_group(tree: &Tree, section: &Section) -> Part {
    let row = |&(entry, reclaim): &(NodeId, Reclaim)| {
        let node = tree.node(entry);
        let path = tree.path(entry);
        Row {
            name: match section.group {
                Group::BuildFolders => with_project(tree, entry),
                _ => tree.title(entry).to_owned(),
            },
            id: Id::unique(("reclaim", path)),
            node: entry,
            is_on_map: true,
            amount: format::size(node.bytes),
            caption: Caption::Cost(reclaim.cost()),
            weight: node.bytes,
            kind: node.kind,
        }
    };
    let listed = section.entries.len().min(LISTED_PER_GROUP);
    let (listed, unlisted) = section.entries.split_at(listed);
    let unlisted_size = format::size(tree.total(unlisted.iter().map(|(node, _)| *node)));
    Part {
        heading: Some((
            format!("{}, {}", section.group.title(), format::size(section.bytes)),
            section.group.note(),
        )),
        rows: listed.iter().map(row).collect(),
        footer: match unlisted.len() {
            0 => None,
            1 => Some(format!("And 1 smaller, {unlisted_size}")),
            count => Some(format!("And {count} smaller, {unlisted_size} in total")),
        },
    }
}

fn with_project(tree: &Tree, entry: NodeId) -> String {
    let name = tree.name(entry);
    let project = tree.node(entry).parent.map(|parent| tree.name(parent));
    match project.and_then(|project| project.rsplit('/').next()) {
        Some(project) if !project.is_empty() => format!("{project}/{name}"),
        _ => name.to_owned(),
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

fn show_row(ui: &Ui, row: &Row, share: f32, is_selected: bool, area: Rect) -> Response {
    let response = ui.interact(area, row.id, Sense::click());
    response.widget_info(|| {
        let caption = match &row.caption {
            Caption::Place { relation, folder } => {
                format!("{} {folder}", relation.unwrap_or("in"))
            }
            Caption::Cost(cost) => (*cost).to_owned(),
        };
        let label = format!("{}, {}, {caption}", row.name, row.amount);
        WidgetInfo::selected(Role::Button, true, is_selected, label)
    });
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let painter = ui.painter();
    if response.hovered() || is_selected {
        painter.rect_filled(area, 0.0, HOVER);
    }
    let content = area.shrink2(vec2(SIDE, 0.0));
    let first = STRONG.baseline_in_line(area.top() + ROW_PADDING, LINE_HEIGHT);
    let amount = text::measure(painter, &row.amount, STRONG);
    let room = content.width() - amount.size().x - COLUMN_GAP;
    let amount_left = content.right() - amount.size().x;
    text::draw(painter, amount_left, first, amount, INK);
    if let Some(name) = text::fit(painter, &row.name, STRONG, room) {
        text::draw(painter, content.left(), first, name, INK);
    }
    let second_top = area.top() + ROW_PADDING + LINE_HEIGHT;
    let second = SMALL.baseline_in_line(second_top, SMALL_LINE_HEIGHT);
    match &row.caption {
        Caption::Place { relation, folder } => {
            let mut left = content.left();
            if let Some(relation) = relation {
                let relation = text::measure(painter, relation, SMALL);
                let width = relation.size().x;
                text::draw(painter, left, second, relation, MID);
                left += width + WORD_GAP;
            }
            if let Some(folder) = text::fit_end(painter, folder, SMALL, content.right() - left) {
                text::draw(painter, left, second, folder, MID);
            }
        }
        Caption::Cost(cost) => {
            if let Some(cost) = text::fit(painter, cost, SMALL, content.width()) {
                text::draw(painter, content.left(), second, cost, MID);
            }
        }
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
    painter.rect_filled(filled, 0.0, kind_color(row.kind));
    if response.has_focus() {
        painter.rect_stroke(area, 0.0, Stroke::new(2.0, INK), StrokeKind::Inside);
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
    let cost = node.reclaim.map(Reclaim::cost);
    let shown_cost = cost.filter(|_| !view.is_narrow);
    for note in shown_cost.into_iter().chain(note.as_deref()) {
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
        let notes: Vec<_> = cost.into_iter().chain(note.as_deref()).collect();
        let notes = notes.join(". ");
        WidgetInfo::labeled(
            Role::Label,
            true,
            format!("{name}, {path}, {size}. {notes}"),
        )
    });
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
    top
}
