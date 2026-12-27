use std::sync::Arc;

use eframe::egui::{
    Color32, Galley, Id, Key, Modifiers, Rect, Role, ScrollArea, Sense, Shape, Stroke, Ui,
    UiBuilder, WidgetInfo, accesskit::Live, pos2, vec2,
};

use crate::{
    button::{self, Button},
    cleaner::{Notice, counted, items_counted},
    format,
    hold::HoldButton,
    nix::Plan,
    panel::style_scroll_bar,
    text::{self, TextStyle},
    theme::{INK, LINE, MID, SURFACE},
};

const WIDEST: f32 = 920.0;
const SIDE: f32 = 24.0;
const TOP: f32 = 26.0;
const BOTTOM: f32 = 40.0;
const SECTION_GAP: f32 = 22.0;
const SECTION_RULE: f32 = 2.0;
const SECTION_TOP: f32 = 14.0;
const SECTION_BOTTOM: f32 = 20.0;
const ROW_PADDING: f32 = 11.0;
const COLUMN_GAP: f32 = 18.0;
const HOLD_GAP: f32 = 16.0;
const LINE_HEIGHT: f32 = 19.6;
const SMALL_LINE_HEIGHT: f32 = 18.2;
const LISTED_IN_TRASH: usize = 12;
const MOST_ROWS: usize = 40;

const TITLE: TextStyle = TextStyle::new(30.0, 800.0).tracked(-0.02);
const TITLE_HEIGHT: f32 = 42.0;
const HEADING: TextStyle = TextStyle::new(17.0, 700.0);
const HEADING_HEIGHT: f32 = 23.8;
const BODY: TextStyle = TextStyle::new(14.0, 400.0);
const STRONG: TextStyle = TextStyle::new(14.0, 600.0);
const SMALL: TextStyle = TextStyle::new(13.0, 400.0);

pub struct Item {
    pub shown: String,
    pub path: String,
    pub amount: String,
    pub note: String,
}

pub struct TrashContents {
    pub amount: String,
    pub count: usize,
    pub largest: Vec<(String, String)>,
}

pub struct OldPackages<'a> {
    pub plan: Result<&'a Plan, &'a str>,
    pub waiting: Option<&'a str>,
}

pub struct View<'a> {
    pub items: &'a [Item],
    pub total: String,
    pub movable: usize,
    pub trash: Result<TrashContents, String>,
    pub old_packages: Option<OldPackages<'a>>,
    pub notice: &'a Notice,
    pub undoable: usize,
    pub waiting: Option<&'a str>,
    pub is_busy: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Choice {
    Back,
    Keep(String),
    Undo,
    Trash,
    Empty,
    Collect,
}

pub struct Review {
    trash: HoldButton,
    empty: HoldButton,
    collect: HoldButton,
}

impl Default for Review {
    fn default() -> Self {
        Self {
            trash: HoldButton::new(""),
            empty: HoldButton::new(""),
            collect: HoldButton::new(""),
        }
    }
}

impl Review {
    pub fn show(&mut self, ui: &mut Ui, view: &View, area: Rect) -> Option<Choice> {
        let has_left = !view.is_busy
            && ui.input_mut(|input| {
                input.consume_key(Modifiers::NONE, Key::Escape)
                    || input.consume_key(Modifiers::NONE, Key::Backspace)
            });
        if has_left {
            return Some(Choice::Back);
        }
        let builder = UiBuilder::new().max_rect(area).id_salt("review");
        ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(area.intersect(ui.clip_rect()));
            style_scroll_bar(ui);
            ScrollArea::vertical()
                .id_salt("review list")
                .auto_shrink(false)
                .show(ui, |ui| self.show_page(ui, view, area.width()))
                .inner
        })
        .inner
    }

    fn show_page(&mut self, ui: &mut Ui, view: &View, width: f32) -> Option<Choice> {
        let start = ui.cursor().min;
        let column = (width - SIDE * 2.0).min(WIDEST);
        let left = (start.x + (width - column) / 2.0).round();
        let mut page = Page {
            ui,
            left,
            right: left + column,
            y: start.y + TOP,
        };
        let mut choice = None;

        let back = Button {
            is_enabled: !view.is_busy,
            ..Button::new(Id::unique("back to map"), "Back to map")
        };
        if back.show(page.ui, pos2(page.left, page.y)) {
            choice = Some(Choice::Back);
        }
        page.y += button::HEIGHT + 10.0;
        page.line("Review cleanup", TITLE, INK, TITLE_HEIGHT);
        page.paragraph(
            "Nothing is deleted until you hold a button on this page. Pressing Enter does nothing.",
            BODY,
            MID,
            LINE_HEIGHT,
        );

        if page.show_notice(view) {
            choice = Some(Choice::Undo);
        }
        if !view.items.is_empty() {
            let chosen = page.section(|page| self.show_items(page, view));
            choice = choice.or(chosen);
        }
        match &view.trash {
            Ok(trash) if trash.count > 0 => {
                let chosen = page.section(|page| self.show_trash(page, view, trash));
                choice = choice.or(chosen);
            }
            Ok(_) if view.items.is_empty() && view.old_packages.is_none() => {
                page.y += SECTION_GAP;
                let text = "The cleanup list and the trash are empty.";
                page.paragraph(text, BODY, INK, LINE_HEIGHT);
            }
            Ok(_) => {}
            Err(reason) => {
                page.y += SECTION_GAP;
                page.paragraph(reason, BODY, INK, LINE_HEIGHT);
            }
        }
        if let Some(old_packages) = &view.old_packages {
            let chosen = page.section(|page| self.show_old_packages(page, view, old_packages));
            choice = choice.or(chosen);
        }
        let height = page.y + BOTTOM - start.y;
        ui.allocate_exact_size(vec2(width, height), Sense::hover());
        choice
    }

    fn show_items(&mut self, page: &mut Page, view: &View) -> Option<Choice> {
        page.heading("Move to trash", &view.total);
        page.paragraph(
            "You can undo this. The space is freed when you empty the trash. \
             Folders that share data, such as pnpm packages, can free less than their size.",
            BODY,
            MID,
            LINE_HEIGHT,
        );
        let mut choice = None;
        let mut next_focus = None;
        for (position, item) in view.items.iter().enumerate() {
            let keep = Some((item, view.is_busy));
            if page.item(&item.path, &item.amount, &item.note, keep) {
                choice = Some(Choice::Keep(item.shown.clone()));
                let next = view.items.get(position + 1);
                let next = next.or(view.items[..position].last());
                next_focus = next.map(|next| (keep_id(item), keep_id(next)));
            }
        }
        if let Some((from, to)) = next_focus {
            page.move_focus(from, to);
        }
        let label = format!("Hold to move {} to trash", items_counted(view.movable));
        self.trash.relabel(label);
        let is_ready = view.waiting.is_none() && !view.is_busy && view.movable > 0;
        page.hold(&mut self.trash, is_ready, view.waiting)
            .then_some(Choice::Trash)
            .or(choice)
    }

    fn show_trash(
        &mut self,
        page: &mut Page,
        view: &View,
        trash: &TrashContents,
    ) -> Option<Choice> {
        page.heading("Empty trash", &trash.amount);
        page.paragraph(
            "Permanent. This frees the space for good and can't be undone.",
            BODY,
            MID,
            LINE_HEIGHT,
        );
        for (path, amount) in trash.largest.iter().take(LISTED_IN_TRASH) {
            page.item(path, amount, "", None);
        }
        page.unlisted(trash.count - trash.largest.len().min(LISTED_IN_TRASH));
        let label = format!("Hold to permanently delete {}", items_counted(trash.count));
        self.empty.relabel(label);
        let is_ready = view.waiting.is_none() && !view.is_busy;
        page.hold(&mut self.empty, is_ready, view.waiting)
            .then_some(Choice::Empty)
    }

    fn show_old_packages(
        &mut self,
        page: &mut Page,
        view: &View,
        OldPackages { plan, waiting }: &OldPackages,
    ) -> Option<Choice> {
        let plan = match plan {
            Ok(plan) => plan,
            Err(reason) => {
                page.heading("Remove old Nix packages", "");
                page.paragraph(reason, BODY, INK, LINE_HEIGHT);
                return None;
            }
        };
        let mut amount = format::size(plan.bytes);
        if plan.unmeasured > 0 {
            amount = format!("At least {amount}");
        }
        page.heading("Remove old Nix packages", &amount);
        if plan.is_empty() {
            page.paragraph("There is nothing left to remove.", BODY, INK, LINE_HEIGHT);
            return None;
        }
        let packages = counted(plan.packages, "package");
        if plan.generations.is_empty() {
            page.paragraph(
                "Permanent. A package needed again is downloaded or built again.",
                BODY,
                MID,
                LINE_HEIGHT,
            );
        } else {
            page.paragraph(
                "Permanent, and asks for your password. You can't go back to a removed \
                 generation. The boot menu lists it until the next rebuild, but it won't start. \
                 A package needed again is downloaded or built again.",
                BODY,
                MID,
                LINE_HEIGHT,
            );
            let generations = counted(plan.generations.len(), "generation");
            page.group(&format!("{generations}, with the size each holds alone"));
            for generation in &plan.generations {
                let name = format!("Generation {}", generation.number);
                let day = format::local_day(generation.created);
                page.item(&name, &format::size(generation.alone), &day, None);
            }
        }
        if plan.packages > 0 {
            page.group(&format!("{packages} that nothing else uses"));
        }
        for (path, bytes) in &plan.named {
            let amount = bytes.map_or("Not measured".to_owned(), format::size);
            page.item(path, &amount, "", None);
        }
        page.unlisted(plan.packages.saturating_sub(plan.named.len()));
        let removed = match (plan.generations.len(), plan.packages) {
            (0, 0) => "leftover files".to_owned(),
            (0, _) => packages,
            (count, _) => counted(count, "generation"),
        };
        self.collect
            .relabel(format!("Hold to permanently remove {removed}"));
        let is_ready = waiting.is_none() && !view.is_busy;
        page.hold(&mut self.collect, is_ready, *waiting)
            .then_some(Choice::Collect)
    }
}

struct Page<'a> {
    ui: &'a mut Ui,
    left: f32,
    right: f32,
    y: f32,
}

fn keep_id(item: &Item) -> Id {
    Id::unique(("keep", &item.shown))
}

impl Page<'_> {
    fn move_focus(&self, from: Id, to: Id) {
        self.ui.memory_mut(|memory| {
            if memory.has_focus(from) {
                memory.request_focus(to);
            }
        });
    }

    fn lay_out(&self, text: &str, style: TextStyle, height: f32, width: f32) -> Arc<Galley> {
        let parts = [(text, style, INK)];
        text::paragraph(self.ui.painter(), &parts, width, height, MOST_ROWS)
    }

    fn line(&mut self, text: &str, style: TextStyle, color: Color32, height: f32) {
        let galley = text::measure(self.ui.painter(), text, style);
        let baseline = style.baseline_in_line(self.y, height);
        text::draw(self.ui.painter(), self.left, baseline, galley, color);
        self.y += height;
    }

    fn paragraph(&mut self, text: &str, style: TextStyle, color: Color32, height: f32) {
        let width = self.right - self.left;
        let painter = self.ui.painter();
        let galley = text::paragraph(painter, &[(text, style, color)], width, height, MOST_ROWS);
        let baseline = style.baseline_in_line(self.y, height);
        self.y += galley.size().y;
        text::draw(painter, self.left, baseline, galley, color);
    }

    fn group(&mut self, title: &str) {
        self.y += HOLD_GAP;
        self.paragraph(title, STRONG, INK, LINE_HEIGHT);
    }

    fn unlisted(&mut self, count: usize) {
        if count > 0 {
            self.y += ROW_PADDING;
            let text = format!("And {count} more, which are removed too");
            self.paragraph(&text, BODY, MID, LINE_HEIGHT);
        }
    }

    fn heading(&mut self, title: &str, amount: &str) {
        let painter = self.ui.painter();
        let amount = text::measure(painter, amount, HEADING);
        let baseline = HEADING.baseline_in_line(self.y, HEADING_HEIGHT);
        let left = self.right - amount.size().x;
        text::draw(painter, left, baseline, amount, INK);
        self.line(title, HEADING, INK, HEADING_HEIGHT);
    }

    fn section<T>(&mut self, show: impl FnOnce(&mut Self) -> T) -> T {
        self.y += SECTION_GAP;
        let top = self.y;
        let edges = (self.left, self.right);
        let background = self.ui.painter().add(Shape::Noop);
        let rule = self.ui.painter().add(Shape::Noop);
        self.y += SECTION_RULE + SECTION_TOP;
        self.left += SIDE;
        self.right -= SIDE;
        let shown = show(self);
        (self.left, self.right) = edges;
        self.y += SECTION_BOTTOM;
        let block = Rect::from_min_max(pos2(self.left, top), pos2(self.right, self.y));
        let painter = self.ui.painter();
        painter.set(background, Shape::rect_filled(block, 0.0, SURFACE));
        let edge = block.with_max_y(top + SECTION_RULE);
        painter.set(rule, Shape::rect_filled(edge, 0.0, INK));
        shown
    }

    fn show_notice(&mut self, view: &View) -> bool {
        let Notice { text, left } = view.notice;
        if text.is_empty() && view.undoable == 0 {
            return false;
        }
        let label = format!("Undo moving {}", items_counted(view.undoable));
        self.section(|page| {
            let top = page.y;
            let undo = Button {
                is_enabled: !view.is_busy && view.waiting.is_none(),
                ..Button::new(Id::unique("undo"), &label)
            };
            let right = page.right;
            let undo_width = undo.size(page.ui.painter()).x;
            let is_beside = right - page.left > undo_width * 2.5;
            if view.undoable > 0 && is_beside {
                page.right -= undo_width + COLUMN_GAP;
                page.y += (button::HEIGHT - LINE_HEIGHT) / 2.0;
            }
            page.paragraph(text, STRONG, INK, LINE_HEIGHT);
            for (path, reason) in left {
                page.y += 6.0;
                page.paragraph(path, BODY, INK, LINE_HEIGHT);
                page.paragraph(reason, SMALL, MID, SMALL_LINE_HEIGHT);
            }
            let block = Rect::from_min_max(pos2(page.left, top), pos2(page.right, page.y));
            let response = page
                .ui
                .interact(block, Id::unique("cleanup notice"), Sense::hover());
            response.widget_info(|| {
                let left = left
                    .iter()
                    .map(|(path, reason)| format!(" {path}: {reason}"));
                WidgetInfo::labeled(Role::Label, true, text.clone() + &left.collect::<String>())
            });
            page.ui
                .ctx()
                .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
            page.right = right;
            if view.undoable == 0 {
                return false;
            }
            let position = if is_beside {
                pos2(right - undo_width, top)
            } else {
                page.y += 10.0;
                pos2(page.left, page.y)
            };
            let is_undone = undo.show(page.ui, position);
            page.y = page.y.max(position.y + button::HEIGHT);
            is_undone
        })
    }

    fn item(&mut self, path: &str, amount: &str, note: &str, keep: Option<(&Item, bool)>) -> bool {
        let spoken = format!("Keep {path}");
        let keep = keep.map(|(item, is_busy)| Button {
            spoken: &spoken,
            is_enabled: !is_busy,
            ..Button::new(keep_id(item), "Keep")
        });
        let painter = self.ui.painter();
        let keep_size = keep.as_ref().map(|keep| keep.size(painter));
        let amount_right = self.right - keep_size.map_or(0.0, |size| size.x + COLUMN_GAP);
        let measured = text::measure(painter, amount, STRONG);
        let amount_left = amount_right - measured.size().x;
        let width = amount_left - COLUMN_GAP - self.left;
        let name = self.lay_out(path, STRONG, LINE_HEIGHT, width);
        let name_height = name.size().y;
        let note_text = (!note.is_empty()).then(|| {
            let parts = [(note, SMALL, MID)];
            text::paragraph(painter, &parts, width, SMALL_LINE_HEIGHT, MOST_ROWS)
        });
        let note_height = note_text.as_ref().map_or(0.0, |note| 2.0 + note.size().y);
        let least = keep_size.map_or(0.0, |size| size.y);
        let height = (name_height + note_height).max(least) + ROW_PADDING * 2.0;
        let row = Rect::from_min_max(pos2(self.left, self.y), pos2(self.right, self.y + height));
        let response = self
            .ui
            .interact(row, Id::unique(("review", path)), Sense::hover());
        response.widget_info(|| {
            WidgetInfo::labeled(Role::Label, true, format!("{path}, {amount}. {note}"))
        });
        let painter = self.ui.painter();
        let top = row.top() + ROW_PADDING;
        let baseline = STRONG.baseline_in_line(top, LINE_HEIGHT);
        text::draw(painter, self.left, baseline, name, INK);
        text::draw(painter, amount_left, baseline, measured, INK);
        if let Some(note) = note_text {
            let baseline = SMALL.baseline_in_line(top + name_height + 2.0, SMALL_LINE_HEIGHT);
            text::draw(painter, self.left, baseline, note, MID);
        }
        let rule = Stroke::new(1.0, LINE);
        painter.hline(row.x_range(), row.bottom() - 0.5, rule);
        self.y = row.bottom();
        keep.zip(keep_size).is_some_and(|(keep, size)| {
            let position = pos2(self.right - size.x, row.center().y - size.y / 2.0);
            keep.show(self.ui, position)
        })
    }

    fn hold(&mut self, button: &mut HoldButton, is_ready: bool, waiting: Option<&str>) -> bool {
        self.y += HOLD_GAP;
        let size = button.size(self.ui.painter());
        let size = vec2(size.x.min(self.right - self.left), size.y);
        let area = Rect::from_min_size(pos2(self.left, self.y), size);
        let is_confirmed = button.show(self.ui, area, is_ready);
        self.y = area.bottom();
        if let Some(waiting) = waiting {
            self.y += 8.0;
            self.paragraph(waiting, SMALL, MID, SMALL_LINE_HEIGHT);
        }
        is_confirmed
    }
}
