use std::sync::Arc;

use eframe::egui::{
    Align, Color32, Galley, Id, Key, Modifiers, Pos2, Rect, Role, ScrollArea, Sense, Shape, Stroke,
    Ui, UiBuilder, WidgetInfo, accesskit::Live, pos2, style::ScrollAnimation, vec2,
};

use crate::{
    button::{self, Button},
    cleaner::{Notice, counted, items_counted},
    format,
    hold::HoldButton,
    nix::Plan,
    panel::style_scroll_bar,
    text::{self, TextStyle},
    theme,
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
const MOST_ROWS: usize = 40;
const RESULT_PADDING: f32 = 12.0;
const BUTTON_GAP: f32 = 10.0;
const ESTIMATE_HEIGHT: f32 = 24.0;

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
    pub removable: usize,
    pub items: Vec<TrashItem>,
}

pub struct TrashItem {
    pub path: String,
    pub amount: String,
    pub note: String,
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
    page_height: f32,
    are_reasons_wanted: bool,
}

impl Default for Review {
    fn default() -> Self {
        Self {
            trash: HoldButton::new("").reversible(),
            empty: HoldButton::new(""),
            collect: HoldButton::new(""),
            page_height: 0.0,
            are_reasons_wanted: false,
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
        let result = ResultStrip::measure(ui, view, area);
        let page = area.with_max_y(
            result
                .as_ref()
                .map_or(area.bottom(), |strip| strip.area.top()),
        );
        let has_shrunk = page.height() < self.page_height;
        self.page_height = page.height();
        let scroll = ScrollArea::vertical()
            .id_salt("review list")
            .auto_shrink(false);
        let builder = UiBuilder::new().max_rect(page).id_salt("review");
        let from_page = ui
            .scope_builder(builder, |ui| {
                ui.set_clip_rect(page.intersect(ui.clip_rect()));
                style_scroll_bar(ui);
                let show = |ui: &mut Ui| {
                    let choice = self.show_page(ui, view, page.width());
                    if has_shrunk {
                        keep_focus_in_view(ui);
                    }
                    choice
                };
                scroll.show(ui, show).inner
            })
            .inner;
        let from_strip = match result.and_then(|strip| strip.show(ui, view)) {
            Some(StripChoice::Undo) => Some(Choice::Undo),
            Some(StripChoice::ShowReasons) => {
                self.are_reasons_wanted = true;
                ui.ctx().request_repaint();
                None
            }
            None => None,
        };
        from_page.or(from_strip)
    }

    fn show_page(&mut self, ui: &mut Ui, view: &View, width: f32) -> Option<Choice> {
        let palette = theme::palette(ui.ctx());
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
        page.line("Review cleanup", TITLE, palette.ink, TITLE_HEIGHT);
        page.paragraph(
            "Hold a button for 1.5 seconds to act. Release early or move away to cancel. \
             Moving to trash can be undone here. The other actions can't.",
            BODY,
            palette.mid,
            LINE_HEIGHT,
        );

        let is_wanted = std::mem::take(&mut self.are_reasons_wanted);
        page.show_reasons(&view.notice.left, is_wanted);
        page.show_estimates(&estimates(view));
        if !view.items.is_empty() {
            let chosen = page.section(|page| self.show_items(page, view));
            choice = choice.or(chosen);
        }
        match &view.trash {
            Ok(trash) if !trash.items.is_empty() => {
                let chosen = page.section(|page| self.show_trash(page, view, trash));
                choice = choice.or(chosen);
            }
            Ok(_) if view.items.is_empty() && view.old_packages.is_none() => {
                page.y += SECTION_GAP;
                let text = "The cleanup list and the trash are empty.";
                page.paragraph(text, BODY, palette.ink, LINE_HEIGHT);
            }
            Ok(_) => {}
            Err(reason) => {
                page.y += SECTION_GAP;
                page.paragraph(reason, BODY, palette.ink, LINE_HEIGHT);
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
        let palette = theme::palette(page.ui.ctx());
        page.heading("Move to trash", &view.total);
        page.paragraph(
            "You can undo this until you close the app or empty the trash. \
             No space is freed until the trash is emptied. \
             Folders that share data, such as pnpm packages, can free less than their size.",
            BODY,
            palette.mid,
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
        let palette = theme::palette(page.ui.ctx());
        page.heading("Empty trash", &trash.amount);
        page.paragraph(
            "Permanent. These items can't be restored, including any you just moved here.",
            BODY,
            palette.mid,
            LINE_HEIGHT,
        );
        for item in &trash.items {
            page.item(&item.path, &item.amount, &item.note, None);
        }
        let count = items_counted(trash.removable);
        let label = format!("Hold to permanently delete {count}");
        self.empty.relabel(label);
        let is_ready = view.waiting.is_none() && !view.is_busy && trash.removable > 0;
        page.hold(&mut self.empty, is_ready, view.waiting)
            .then_some(Choice::Empty)
    }

    fn show_old_packages(
        &mut self,
        page: &mut Page,
        view: &View,
        OldPackages { plan, waiting }: &OldPackages,
    ) -> Option<Choice> {
        let palette = theme::palette(page.ui.ctx());
        let plan = match plan {
            Ok(plan) => plan,
            Err(reason) => {
                page.heading("Remove old Nix packages", "");
                page.paragraph(reason, BODY, palette.ink, LINE_HEIGHT);
                return None;
            }
        };
        page.heading("Remove old Nix packages", &plan_amount(plan));
        if plan.is_empty() {
            page.paragraph(
                "There is nothing left to remove.",
                BODY,
                palette.ink,
                LINE_HEIGHT,
            );
            return None;
        }
        let packages = counted(plan.packages, "package");
        if plan.generations.is_empty() {
            page.paragraph(
                "Permanent. A package needed again is downloaded or built again.",
                BODY,
                palette.mid,
                LINE_HEIGHT,
            );
        } else {
            page.paragraph(
                "Permanent, and asks for your password. You can't go back to a removed \
                 generation. The boot menu lists it until the next rebuild, but it won't start. \
                 A package needed again is downloaded or built again.",
                BODY,
                palette.mid,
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

fn plan_amount(plan: &Plan) -> String {
    let amount = format::size(plan.bytes);
    if plan.unmeasured > 0 {
        format!("At least {amount}")
    } else {
        amount
    }
}

fn estimates(view: &View) -> Vec<(&'static str, String)> {
    let trash = view.trash.as_ref().ok();
    let trash = trash.filter(|trash| trash.removable > 0);
    let plan = view.old_packages.as_ref().and_then(|old| old.plan.ok());
    let plan = plan.filter(|plan| !plan.is_empty());
    [
        trash.map(|trash| ("Emptying the trash frees now", trash.amount.clone())),
        plan.map(|plan| ("Removing old Nix packages frees now", plan_amount(plan))),
        (view.movable > 0).then(|| {
            let label = "Moving to trash frees only after you empty it";
            (label, format!("Up to {}", view.total))
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn keep_focus_in_view(ui: &Ui) {
    let focused = ui.memory(|memory| memory.focused());
    let is_in_page = |id: &Id| ![undo_id(), reasons_id()].contains(id);
    if let Some(focused) = focused.filter(is_in_page)
        && let Some(response) = ui.ctx().read_response(focused)
    {
        ui.scroll_to_rect(response.rect, None);
    }
}

fn undo_id() -> Id {
    Id::unique("undo")
}

fn reasons_id() -> Id {
    Id::unique("show reasons")
}

enum StripChoice {
    Undo,
    ShowReasons,
}

struct ResultStrip {
    area: Rect,
    left: f32,
    text: Arc<Galley>,
    text_top: f32,
    undo: Option<(String, Pos2)>,
    reasons: Option<Pos2>,
}

impl ResultStrip {
    fn measure(ui: &Ui, view: &View, area: Rect) -> Option<Self> {
        let palette = theme::palette(ui.ctx());
        let Notice { text, left: kept } = view.notice;
        if text.is_empty() && view.undoable == 0 {
            return None;
        }
        let mut shown = if text.is_empty() {
            "Your last move can still be undone.".to_owned()
        } else {
            text.clone()
        };
        if !kept.is_empty() {
            let problems = counted(kept.len(), "problem");
            shown.push_str(&format!(" {problems} listed above."));
        }
        let painter = ui.painter();
        let column = (area.width() - SIDE * 2.0).min(WIDEST);
        let left = (area.left() + (area.width() - column) / 2.0).round();
        let undo =
            (view.undoable > 0).then(|| format!("Undo moving {}", items_counted(view.undoable)));
        let undo_width = undo
            .as_ref()
            .map(|label| Button::new(undo_id(), label).size(painter).x);
        let reasons_width = (!kept.is_empty()).then(|| reasons_button().size(painter).x);
        let widths = [reasons_width, undo_width];
        let widths = widths.iter().flatten().map(|width| width + BUTTON_GAP);
        let buttons = (widths.sum::<f32>() - BUTTON_GAP).max(0.0);
        let is_beside = buttons > 0.0 && buttons + COLUMN_GAP <= column / 2.0;
        let text_width = if is_beside {
            column - buttons - COLUMN_GAP
        } else {
            column
        };
        let parts = [(shown.as_str(), STRONG, palette.ink)];
        let text = text::paragraph(painter, &parts, text_width, LINE_HEIGHT, MOST_ROWS);
        let text_height = text.size().y;
        let height = if is_beside {
            text_height.max(button::HEIGHT)
        } else if buttons > 0.0 {
            text_height + BUTTON_GAP + button::HEIGHT
        } else {
            text_height
        };
        let strip_height = SECTION_RULE + RESULT_PADDING * 2.0 + height;
        let area = area.with_min_y((area.bottom() - strip_height).round());
        let top = area.top() + SECTION_RULE + RESULT_PADDING;
        let (text_top, mut x, y) = if is_beside {
            let text_top = top + (height - text_height) / 2.0;
            let button_top = top + (height - button::HEIGHT) / 2.0;
            (text_top, left + column - buttons, button_top)
        } else {
            (top, left, top + text_height + BUTTON_GAP)
        };
        let mut place = |width: f32| {
            let position = pos2(x, y);
            x += width + BUTTON_GAP;
            position
        };
        let reasons = reasons_width.map(&mut place);
        let undo = undo.zip(undo_width.map(&mut place));
        Some(Self {
            area,
            left,
            text,
            text_top,
            undo,
            reasons,
        })
    }

    fn show(self, ui: &Ui, view: &View) -> Option<StripChoice> {
        let palette = theme::palette(ui.ctx());
        let painter = ui.painter();
        painter.rect_filled(self.area, 0.0, palette.surface);
        let edge = self.area.with_max_y(self.area.top() + SECTION_RULE);
        painter.rect_filled(edge, 0.0, palette.ink);
        let baseline = STRONG.baseline_in_line(self.text_top, LINE_HEIGHT);
        let response = ui.interact(self.area, Id::unique("cleanup notice"), Sense::hover());
        response.widget_info(|| {
            let kept = view.notice.left.iter();
            let kept = kept.map(|(path, reason)| format!(" {path}: {reason}"));
            let label = self.text.text().to_owned() + &kept.collect::<String>();
            WidgetInfo::labeled(Role::Label, true, label)
        });
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
        text::draw(painter, self.left, baseline, self.text, palette.ink);
        let mut choice = None;
        if let Some(position) = self.reasons
            && reasons_button().show(ui, position)
        {
            choice = Some(StripChoice::ShowReasons);
        }
        if let Some((label, position)) = self.undo {
            let undo = Button {
                is_enabled: !view.is_busy && view.waiting.is_none(),
                ..Button::new(undo_id(), &label)
            };
            if undo.show(ui, position) {
                choice = Some(StripChoice::Undo);
            }
        }
        choice
    }
}

fn reasons_button() -> Button<'static> {
    Button::new(reasons_id(), "Show why")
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
        let palette = theme::palette(self.ui.ctx());
        let parts = [(text, style, palette.ink)];
        text::paragraph(self.ui.painter(), &parts, width, height, usize::MAX)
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
        let palette = theme::palette(self.ui.ctx());
        self.y += HOLD_GAP;
        self.paragraph(title, STRONG, palette.ink, LINE_HEIGHT);
    }

    fn unlisted(&mut self, count: usize) {
        let palette = theme::palette(self.ui.ctx());
        if count > 0 {
            self.y += ROW_PADDING;
            let text = format!("And {count} more, which are removed too");
            self.paragraph(&text, BODY, palette.mid, LINE_HEIGHT);
        }
    }

    fn heading(&mut self, title: &str, amount: &str) {
        let palette = theme::palette(self.ui.ctx());
        let painter = self.ui.painter();
        let amount = text::measure(painter, amount, HEADING);
        let baseline = HEADING.baseline_in_line(self.y, HEADING_HEIGHT);
        let left = self.right - amount.size().x;
        text::draw(painter, left, baseline, amount, palette.ink);
        self.line(title, HEADING, palette.ink, HEADING_HEIGHT);
    }

    fn section<T>(&mut self, show: impl FnOnce(&mut Self) -> T) -> T {
        let palette = theme::palette(self.ui.ctx());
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
        painter.set(background, Shape::rect_filled(block, 0.0, palette.surface));
        let edge = block.with_max_y(top + SECTION_RULE);
        painter.set(rule, Shape::rect_filled(edge, 0.0, palette.ink));
        shown
    }

    fn show_reasons(&mut self, reasons: &[(String, String)], is_wanted: bool) {
        let palette = theme::palette(self.ui.ctx());
        if reasons.is_empty() {
            return;
        }
        let top = self.y;
        self.section(|page| {
            page.heading("Problems with the last action", "");
            for (path, reason) in reasons {
                page.y += 6.0;
                page.paragraph(path, BODY, palette.ink, LINE_HEIGHT);
                page.paragraph(reason, SMALL, palette.mid, SMALL_LINE_HEIGHT);
            }
        });
        if is_wanted {
            let area = Rect::from_min_max(pos2(self.left, top), pos2(self.right, self.y));
            self.ui
                .scroll_to_rect_animation(area, Some(Align::TOP), ScrollAnimation::none());
        }
    }

    fn show_estimates(&mut self, estimates: &[(&str, String)]) {
        let palette = theme::palette(self.ui.ctx());
        if estimates.is_empty() {
            return;
        }
        self.y += SECTION_GAP;
        self.line("Estimated space", STRONG, palette.ink, ESTIMATE_HEIGHT);
        for (label, amount) in estimates {
            let painter = self.ui.painter();
            let spoken = format!("{label}: {amount}");
            let amount = text::measure(painter, amount, STRONG);
            let amount_left = self.right - amount.size().x;
            let width = amount_left - COLUMN_GAP - self.left;
            let parts = [(*label, BODY, palette.mid)];
            let label_text = text::paragraph(painter, &parts, width, LINE_HEIGHT, MOST_ROWS);
            let top = self.y + (ESTIMATE_HEIGHT - LINE_HEIGHT) / 2.0;
            let height = label_text.size().y + ESTIMATE_HEIGHT - LINE_HEIGHT;
            let row =
                Rect::from_min_max(pos2(self.left, self.y), pos2(self.right, self.y + height));
            let response = self
                .ui
                .interact(row, Id::unique(("estimate", label)), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, spoken.clone()));
            let painter = self.ui.painter();
            let baseline = STRONG.baseline_in_line(top, LINE_HEIGHT);
            text::draw(painter, amount_left, baseline, amount, palette.ink);
            let baseline = BODY.baseline_in_line(top, LINE_HEIGHT);
            text::draw(painter, self.left, baseline, label_text, palette.mid);
            self.y = row.bottom();
        }
    }

    fn item(&mut self, path: &str, amount: &str, note: &str, keep: Option<(&Item, bool)>) -> bool {
        let palette = theme::palette(self.ui.ctx());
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
            let parts = [(note, SMALL, palette.mid)];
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
        text::draw(painter, self.left, baseline, name, palette.ink);
        text::draw(painter, amount_left, baseline, measured, palette.ink);
        if let Some(note) = note_text {
            let baseline = SMALL.baseline_in_line(top + name_height + 2.0, SMALL_LINE_HEIGHT);
            text::draw(painter, self.left, baseline, note, palette.mid);
        }
        let rule = Stroke::new(1.0, palette.line);
        painter.hline(row.x_range(), row.bottom() - 0.5, rule);
        self.y = row.bottom();
        keep.zip(keep_size).is_some_and(|(keep, size)| {
            let position = pos2(self.right - size.x, row.center().y - size.y / 2.0);
            keep.show(self.ui, position)
        })
    }

    fn hold(&mut self, button: &mut HoldButton, is_ready: bool, waiting: Option<&str>) -> bool {
        let palette = theme::palette(self.ui.ctx());
        self.y += HOLD_GAP;
        let size = button.size(self.ui.painter());
        let size = vec2(size.x.min(self.right - self.left), size.y);
        let area = Rect::from_min_size(pos2(self.left, self.y), size);
        let is_confirmed = button.show(self.ui, area, is_ready);
        self.y = area.bottom();
        if let Some(waiting) = waiting {
            self.y += 8.0;
            self.paragraph(waiting, SMALL, palette.mid, SMALL_LINE_HEIGHT);
        }
        is_confirmed
    }
}
