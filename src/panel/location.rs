use std::{
    io::{self, Write},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
};

use eframe::egui::{Context, Id, Pos2, Rect, Role, Sense, Ui, WidgetInfo, accesskit::Live, pos2};

use super::{BODY, BUTTON_ABOVE, COLUMN_GAP, DETAIL_GAP, LINE_HEIGHT, SIDE};
use crate::{
    button::{self, Button},
    text, theme,
};

#[derive(Default)]
pub(super) struct Location {
    request: Option<(Id, Request)>,
    pending: Option<(Id, Receiver<&'static str>)>,
    message: Option<(Id, &'static str)>,
}

enum Request {
    Copy(String),
    OpenParent(String),
}

impl super::Panel {
    pub(crate) fn run_file_action(&mut self, ctx: &Context) {
        let Some((id, request)) = self.location.request.take() else {
            return;
        };
        let (send, receive) = mpsc::channel();
        self.location.pending = Some((id, receive));
        self.location.message = None;
        let context = ctx.clone();
        thread::spawn(move || {
            let message = match request {
                Request::Copy(path) => match copy_path(&path) {
                    Ok(true) => "Path copied",
                    _ => "Could not copy the path.",
                },
                Request::OpenParent(path) => match open_parent(Path::new(&path)) {
                    Ok(true) => "Opened containing folder",
                    _ => "Could not open the containing folder.",
                },
            };
            let _ = send.send(message);
            context.request_repaint();
        });
        ctx.request_repaint();
    }
}

pub(super) struct Actions {
    path: String,
    id: Id,
    copy: Button<'static>,
    open: Button<'static>,
    first: Pos2,
    second: Pos2,
    updated: bool,
}

impl Actions {
    pub(super) fn measure(
        ui: &Ui,
        path: String,
        id: Id,
        width: f32,
        y: &mut f32,
        location: &mut Location,
    ) -> Self {
        let answer = location.pending.as_ref().and_then(|(target, pending)| {
            pending.try_recv().ok().map(|message| (*target, message))
        });
        if answer.is_some() {
            location.pending = None;
            location.message = answer;
        }
        if location.message.is_some_and(|(target, _)| target != id) {
            location.message = None;
        }
        let mut copy = Button::new(id.with("copy"), "Copy path");
        let mut open = Button::new(id.with("open parent"), "Open containing folder");
        copy.is_enabled = location.pending.is_none();
        open.is_enabled = copy.is_enabled;
        let first = pos2(SIDE, *y + BUTTON_ABOVE);
        let next = copy.size(ui.painter()).x + COLUMN_GAP;
        let second = if next + open.size(ui.painter()).x <= width {
            pos2(SIDE + next, first.y)
        } else {
            pos2(SIDE, first.y + button::HEIGHT + DETAIL_GAP)
        };
        *y = second.y + button::HEIGHT;
        if location.message.is_some() {
            *y += DETAIL_GAP + LINE_HEIGHT;
        }
        Self {
            path,
            id,
            copy,
            open,
            first,
            second,
            updated: answer.is_some(),
        }
    }

    pub(super) fn show(self, ui: &Ui, origin: Pos2, location: &mut Location) {
        let first = self.first + origin.to_vec2();
        let second = self.second + origin.to_vec2();
        let copy = self.copy.show(ui, first);
        let open = self.open.show(ui, second);
        if copy {
            location.request = Some((self.id, Request::Copy(self.path)));
        } else if open {
            location.request = Some((self.id, Request::OpenParent(self.path)));
        }
        if let Some((_, message)) = location.message {
            let top = second.y + button::HEIGHT + DETAIL_GAP;
            let label = text::measure(ui.painter(), message, BODY);
            let area = Rect::from_min_size(pos2(first.x, top), label.size());
            let response = ui.interact(area, self.copy.id.with("feedback"), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, message));
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
            if self.updated {
                response.scroll_to_me(None);
            }
            text::draw(
                ui.painter(),
                first.x,
                BODY.baseline_in_line(top, LINE_HEIGHT),
                label,
                theme::palette(ui.ctx()).ink,
            );
        }
    }
}

fn copy_path(path: &str) -> io::Result<bool> {
    let mut child = Command::new(option_env!("DISKTREE_WL_COPY").unwrap_or("wl-copy"))
        .args(["--type", "text/plain;charset=utf-8"])
        .stdin(Stdio::piped())
        .spawn()?;
    let written = child.stdin.take().unwrap().write_all(path.as_bytes());
    let status = child.wait()?;
    Ok(written.is_ok() && status.success())
}

fn open_parent(path: &Path) -> io::Result<bool> {
    let folder = path.parent().unwrap_or(path);
    if !folder.is_dir() {
        return Ok(false);
    }
    Command::new(option_env!("DISKTREE_GIO").unwrap_or("gio"))
        .arg("open")
        .arg(folder)
        .status()
        .map(|status| status.success())
}
