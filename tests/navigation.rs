use std::sync::Arc;

use disktree::{
    app::App,
    changes::Comparison,
    motion::Motion,
    nix::Nix,
    sample,
    scan::{Progress, Update},
};
use eframe::egui::{
    CentralPanel, Color32, Context, Event, Frame, Id, Key, Modifiers, PointerButton, Pos2,
    RawInput, Rect, Shape, epaint::ClippedShape, pos2,
};

const HOME: &str = "/home/phagmaier";
const PROJECTS_HEADER: Pos2 = pos2(850.0, 189.0);
const HADES_FILE: Pos2 = pos2(200.0, 400.0);
const WHOLE_DISK: Pos2 = pos2(60.0, 153.0);
const WIDE: [f32; 2] = [1440.0, 900.0];
const STOPS_BEFORE_MAP: usize = 1 + 5 + 2;
const STOPS_BEFORE_ROWS: usize = STOPS_BEFORE_MAP + 1 + 4;
const DIM: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x32);
const INK: Color32 = Color32::from_rgb(0xe8, 0xe6, 0xe1);
const RED: Color32 = Color32::from_rgb(0xff, 0x4a, 0x3d);

struct Session {
    ctx: Context,
    app: App,
    time: f64,
    size: [f32; 2],
    shapes: Vec<ClippedShape>,
}

impl Session {
    fn open() -> Self {
        Self::with(WIDE, Motion::default())
    }

    fn with(size: [f32; 2], motion: Motion) -> Self {
        let ctx = Context::default();
        let app = App::sample(&ctx).with_motion(motion);
        let mut session = Self {
            ctx,
            app,
            time: 0.0,
            size,
            shapes: Vec::new(),
        };
        session.send(vec![]);
        session.send(vec![]);
        session
    }

    fn send(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size.into())),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| {
            CentralPanel::default()
                .frame(Frame::NONE)
                .show(ui, |ui| app.draw(ui));
        });
        self.shapes = std::mem::take(&mut output.shapes);
        output.drop_without_applying_deltas();
    }

    fn settle(&mut self) {
        self.time += 1.0;
        self.send(vec![]);
    }

    fn click(&mut self, pos: Pos2) -> String {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.send(vec![Event::PointerMoved(pos)]);
        self.send(vec![button(true)]);
        self.send(vec![button(false)]);
        self.app.open_folder()
    }

    fn press(&mut self, key: Key) -> String {
        self.send(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        self.send(vec![]);
        self.app.open_folder()
    }

    fn search(&mut self, query: &str) {
        self.send(vec![Event::Key {
            key: Key::F,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        }]);
        self.send(vec![Event::Text(query.into())]);
        self.settle();
    }

    fn bounds(&self, name: &str) -> Rect {
        self.ctx.read_response(Id::unique(name)).unwrap().rect
    }

    fn complete_rows(&self) -> usize {
        let tree = sample::tree();
        tree.largest_items(tree.find(HOME).unwrap(), 14)
            .into_iter()
            .filter_map(|item| {
                self.ctx
                    .read_response(Id::unique(("largest", tree.path(item))))
            })
            .filter(|row| row.interact_rect.contains_rect(row.rect))
            .count()
    }

    fn selected(&self) -> Option<String> {
        self.app.selected_item()
    }

    fn outlines(&self, color: Color32) -> Vec<Rect> {
        self.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(rect) if rect.stroke.color == color && rect.stroke.width >= 2.0 => {
                    Some(rect.rect.intersect(clipped.clip_rect))
                }
                _ => None,
            })
            .collect()
    }

    fn dimmed_blocks(&self) -> Vec<Rect> {
        self.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(rect) if rect.fill == DIM => Some(rect.rect),
                _ => None,
            })
            .collect()
    }

    fn striped_blocks(&self) -> Vec<Rect> {
        self.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Mesh(mesh) => Some(mesh.calc_bounds()),
                _ => None,
            })
            .collect()
    }

    fn block_label(&self, name: &str) -> Pos2 {
        let label = self
            .texts()
            .into_iter()
            .find(|(text, rect)| text == name && rect.right() < WIDE[0] - 372.0);
        let (_, label) = label.unwrap_or_else(|| panic!("{name} has no block"));
        label.center()
    }

    fn texts(&self) -> Vec<(String, Rect)> {
        self.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Text(text) => {
                    let rect = Rect::from_min_size(text.pos, text.galley.size());
                    Some((text.galley.text().to_owned(), rect))
                }
                _ => None,
            })
            .collect()
    }

    fn position_of(&self, wanted: &str) -> Rect {
        let texts = self.texts();
        let found = texts.iter().rev().find(|(text, _)| text == wanted);
        found
            .unwrap_or_else(|| panic!("{wanted} isn't shown: {texts:?}"))
            .1
    }
}

#[test]
fn clicking_a_folder_opens_it_and_escape_or_backspace_goes_up() {
    let mut session = Session::open();
    assert_eq!(session.app.open_folder(), HOME);
    assert_eq!(session.click(PROJECTS_HEADER), "/home/phagmaier/Projects");
    assert_eq!(session.press(Key::Escape), HOME);
    assert_eq!(session.press(Key::Backspace), "/");
    assert_eq!(session.press(Key::Backspace), "/");
}

#[test]
fn clicking_a_file_selects_it_in_the_open_folder() {
    let mut session = Session::open();
    assert_eq!(session.click(HADES_FILE), HOME);
    let hades = "/home/phagmaier/.local/share/Steam/Hades II";
    assert_eq!(session.selected().as_deref(), Some(hades));
    session.settle();
    session.position_of("11.8 GB on disk, listed as 12.1 GB");
    session.position_of("15% of this view");
}

#[test]
fn the_path_bar_opens_a_parent_folder() {
    let mut session = Session::open();
    session.click(PROJECTS_HEADER);
    assert_eq!(session.click(WHOLE_DISK), "/");
}

#[test]
fn arrows_enter_and_backspace_browse_without_a_pointer() {
    let mut session = Session::open();
    let first = "/home/phagmaier/.local/share";
    assert_eq!(session.selected(), None);
    session.press(Key::ArrowRight);
    assert_eq!(session.selected().as_deref(), Some(first));
    session.press(Key::ArrowDown);
    assert_eq!(
        session.selected().as_deref(),
        Some("/home/phagmaier/Videos")
    );
    session.press(Key::ArrowLeft);
    session.press(Key::ArrowUp);
    let last = session.selected().unwrap();
    assert_ne!(last, first);
    session.press(Key::ArrowRight);
    assert_eq!(session.selected().as_deref(), Some(first));

    assert_eq!(session.press(Key::Enter), first);
    assert_eq!(session.selected(), None);
    session.press(Key::ArrowRight);
    assert_eq!(session.press(Key::Enter), format!("{first}/Steam"));
    assert_eq!(session.press(Key::Backspace), first);
    assert_eq!(session.selected().unwrap(), format!("{first}/Steam"));
    session.press(Key::Space);
    assert_eq!(session.app.open_folder(), first);
}

#[test]
fn every_tab_stop_shows_where_the_focus_is() {
    let mut session = Session::open();
    session.settle();
    assert!(session.outlines(INK).is_empty());
    let mut stops = Vec::new();
    for _ in 0..40 {
        session.press(Key::Tab);
        let focused = session.ctx.memory(|memory| memory.focused());
        let Some(focused) = focused else { break };
        if stops.contains(&focused) {
            break;
        }
        session.settle();
        let visible = session
            .outlines(INK)
            .into_iter()
            .filter(|rect| rect.width() > 4.0 && rect.height() > 4.0);
        assert!(visible.count() > 0, "stop {} is invisible", stops.len());
        stops.push(focused);
    }
    assert_eq!(stops.len(), STOPS_BEFORE_ROWS + 14 + 1);
}

#[test]
fn the_map_keeps_its_keys_while_it_has_the_focus() {
    let mut session = Session::open();
    for _ in 0..=STOPS_BEFORE_MAP {
        session.press(Key::Tab);
    }
    let map = session.ctx.memory(|memory| memory.focused());
    session.press(Key::ArrowRight);
    session.press(Key::ArrowRight);
    assert_eq!(
        session.selected().as_deref(),
        Some("/home/phagmaier/Videos")
    );
    assert_eq!(session.press(Key::Enter), "/home/phagmaier/Videos");
    assert_eq!(session.press(Key::Escape), HOME);
    assert_eq!(session.ctx.memory(|memory| memory.focused()), map);
}

#[test]
fn choosing_a_listed_item_reveals_it_on_the_map() {
    let tree = sample::tree();
    let largest = tree.largest_items(tree.root(), 14);
    for (row, &item) in largest.iter().enumerate() {
        let mut session = Session::open();
        session.press(Key::Backspace);
        for _ in 0..STOPS_BEFORE_ROWS + row {
            session.press(Key::Tab);
        }
        session.press(Key::Enter);
        session.settle();
        let selected = session.selected().unwrap();
        assert_eq!(selected, tree.path(item));
        let folder = session.app.open_folder();
        assert!(selected.starts_with(&folder), "{selected} in {folder}");
        let [outline] = session.outlines(RED)[..] else {
            panic!("{selected} isn't outlined");
        };
        assert!(outline.width() >= 12.0 && outline.height() >= 12.0);
        assert!(outline.right() < WIDE[0] - 372.0, "{selected}: {outline:?}");
    }
}

#[test]
fn hovering_a_listed_item_outlines_it_and_hovering_a_block_describes_it() {
    let mut session = Session::open();
    session.settle();
    let row = session.position_of("Hollow Knight Silksong");
    session.send(vec![Event::PointerMoved(row.center())]);
    session.send(vec![]);
    let outlines = session.outlines(INK);
    assert_eq!(outlines.len(), 1);
    assert!(outlines[0].right() < WIDE[0] - 372.0);

    session.send(vec![Event::PointerMoved(HADES_FILE)]);
    session.send(vec![]);
    let texts = session.texts();
    assert!(
        texts
            .iter()
            .any(|(text, _)| text.starts_with("11.8 GB, ") && text.ends_with("% of this view")),
        "{texts:?}"
    );
}

#[test]
fn reduced_motion_opens_folders_at_once() {
    let mut session = Session::open();
    session.click(PROJECTS_HEADER);
    assert!(session.app.is_moving(session.time));
    let mut session = Session::with(WIDE, Motion::reduced());
    assert_eq!(session.click(PROJECTS_HEADER), "/home/phagmaier/Projects");
    assert!(!session.app.is_moving(session.time));
}

#[test]
fn a_saved_scan_keeps_the_map_and_complete_rows_visible_across_the_breakpoint() {
    let mut session = Session::open();
    let tree = Arc::new(sample::tree());
    session.app.show_update(Update {
        usage: sample::usage(&tree),
        tree,
        saved_on: Some("2020-12-19T12:00:00Z".parse().unwrap()),
        progress: Progress::Scanning { share: Some(0.4) },
        comparison: Comparison::Pending,
        nix: Nix::Pending,
        notice: None,
        limits: None,
    });
    for width in [1440.0, 1000.0, 999.0, 720.0] {
        session.size = [width, 900.0];
        session.send(vec![]);
        session.settle();
        let map = session.bounds("map");
        let tab = session.position_of("Largest");
        let details = session.position_of("Details");
        let rows = session.complete_rows();
        eprintln!("{width}: map {map:?}, tab {tab:?}, details {details:?}, {rows} full rows");
        assert!(
            session
                .position_of("From 19 Dec 2020, refreshing 40%")
                .bottom()
                < map.top()
        );
        let status = session.position_of("From 19 Dec 2020, refreshing 40%");
        let refresh = session.position_of("Refresh");
        assert!(status.right() < refresh.left() && refresh.bottom() < map.top());
        let line = session
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                Shape::Rect(rect)
                    if rect.fill == INK
                        && rect.rect.height() == 2.0
                        && (rect.rect.left() - status.left()).abs() <= 1.0 =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .expect("progress below the scan status");
        assert!((line.width() - status.width() * 0.4).abs() < 1.0);
        assert!(line.top() > status.bottom());
        assert!(map.height() > 180.0 && map.width() > 500.0);
        assert!(details.bottom() <= 900.0 && details.right() <= width);
        assert!(rows >= 2);
        if width < 1000.0 {
            assert!(map.bottom() < tab.top());
        } else {
            assert!(map.right() < tab.left());
        }
    }
    session.position_of("14 largest files in home/phagmaier");
}

#[test]
fn the_split_moves_by_keyboard_and_pointer_without_losing_either_pane() {
    let mut session = Session::with([720.0, 900.0], Motion::reduced());
    let before = session.bounds("map");
    let rows = session.complete_rows();
    for _ in 0..STOPS_BEFORE_MAP - 1 {
        session.press(Key::Tab);
    }
    let divider = session.bounds("divider");
    assert!(
        session
            .outlines(INK)
            .iter()
            .any(|r| r.contains(divider.center()))
    );
    session.press(Key::ArrowUp);
    assert!(session.bounds("map").bottom() < before.bottom());
    assert_eq!(session.selected(), None);
    session.press(Key::ArrowDown);
    assert_eq!(session.bounds("map"), before);

    let drag = |session: &mut Session, y| {
        let from = pos2(
            session.size[0] / 2.0,
            session.bounds("map").bottom() + divider.height() / 2.0,
        );
        let to = pos2(from.x, y);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        session.send(vec![Event::PointerMoved(from), button(from, true)]);
        session.send(vec![Event::PointerMoved(to)]);
        session.send(vec![button(to, false)]);
        session.settle();
    };
    drag(&mut session, 0.0);
    assert!(session.bounds("map").height() >= 100.0);
    assert!(session.complete_rows() > rows);
    drag(&mut session, 900.0);
    assert!(session.bounds("map").bottom() > before.bottom());
    assert!(session.complete_rows() >= 1);
    session.size = [720.0, 620.0];
    session.send(vec![]);
    session.settle();
    assert!(session.complete_rows() >= 1);
    assert!(session.bounds("map").height() >= 100.0);
    let resized = session.bounds("map");
    session.press(Key::ArrowUp);
    assert!(session.bounds("map").height() < resized.height());
}

#[test]
fn a_long_path_stays_inside_a_narrow_window() {
    let folder = "/home/phagmaier/.local/share/Steam";
    for width in [260.0, 330.0, 420.0, 990.0] {
        let mut session = Session::with([width, 900.0], Motion::reduced());
        session.app.zoom_to(folder, 0.0);
        session.settle();
        let whole = session.position_of("Whole disk");
        let path: Vec<_> = session
            .texts()
            .into_iter()
            .filter(|(_, rect)| (rect.center().y - whole.center().y).abs() < 3.0)
            .collect();
        let (last, rect) = path.last().unwrap();
        assert!(rect.right() <= width - 12.0, "{path:?} in {width}");
        assert!("Steam".starts_with(last.trim_end_matches('…')), "{path:?}");
        if let Some((_, hidden)) = path[..path.len() - 1].iter().find(|(text, _)| text == "…") {
            let position = hidden.center();
            let is_parent_shown = path.iter().any(|(text, _)| text == ".local/share");
            let deepest_hidden = if is_parent_shown {
                HOME
            } else {
                "/home/phagmaier/.local/share"
            };
            assert_eq!(session.click(position), deepest_hidden);
        } else {
            assert!(width >= 420.0, "{path:?} in {width}");
        }
    }
}

#[test]
fn a_row_reached_by_tab_scrolls_into_view() {
    let mut session = Session::with([1440.0, 700.0], Motion::reduced());
    for _ in 0..STOPS_BEFORE_ROWS + 14 {
        session.press(Key::Tab);
    }
    session.settle();
    session.settle();
    let list_width = 371.0;
    let outlines = session.outlines(INK);
    let is_whole_row = |rect: &Rect| rect.width() == list_width && rect.height() > 60.0;
    assert!(outlines.iter().any(is_whole_row), "{outlines:?}");
}

#[test]
fn clicking_a_listed_item_selects_it() {
    let mut session = Session::open();
    session.settle();
    let row = session.position_of("Hollow Knight Silksong");
    session.click(row.center());
    let selected = session.selected().unwrap();
    assert_eq!(
        selected,
        "/home/phagmaier/.local/share/Steam/Hollow Knight Silksong"
    );
}

#[test]
fn hovering_another_row_keeps_the_selection_and_keyboard_focus_visible() {
    let mut session = Session::open();
    for _ in 0..=STOPS_BEFORE_ROWS {
        session.press(Key::Tab);
    }
    session.press(Key::Enter);
    let selected = session.position_of("11.8 GB").center();
    let hovered = session.position_of("Hollow Knight Silksong").center();
    session.send(vec![Event::PointerMoved(hovered)]);
    session.settle();

    let focus = session.outlines(INK);
    assert!(focus.iter().any(|rect| rect.contains(selected)));
    let other = session.block_label("Hollow Knight Silksong");
    assert!(focus.iter().any(|rect| rect.contains(other)));
    assert!(
        session
            .outlines(RED)
            .iter()
            .any(|rect| rect.contains(HADES_FILE))
    );
    let marker = session.shapes.iter().find_map(|shape| match &shape.shape {
        Shape::Rect(rect) if rect.fill == RED && rect.rect.height() > rect.rect.width() => {
            Some(rect.rect)
        }
        _ => None,
    });
    let marker = marker.expect("red left edge on the selected row");
    assert!(marker.right() < selected.x && marker.y_range().contains(selected.y));
    assert!(!marker.y_range().contains(hovered.y));
}

#[test]
fn the_outline_follows_the_pointer_over_a_focused_row() {
    let mut session = Session::open();
    for _ in 0..STOPS_BEFORE_ROWS + 5 {
        session.press(Key::Tab);
    }
    session.send(vec![Event::PointerMoved(HADES_FILE)]);
    session.settle();
    let outlines = session.outlines(INK);
    assert!(outlines.iter().any(|rect| rect.contains(HADES_FILE)));
}

#[test]
fn expanding_a_selection_keeps_the_focused_row_above_the_details() {
    let mut session = Session::with([720.0, 900.0], Motion::reduced());
    let divider = 1;
    for _ in 0..STOPS_BEFORE_ROWS + divider + 3 {
        session.press(Key::Tab);
    }
    session.settle();
    assert_eq!(session.press(Key::Enter), HOME);
    session.settle();
    session.settle();
    let selected = session.selected().unwrap();
    let row = session
        .ctx
        .read_response(Id::unique(("largest", selected)))
        .unwrap();
    assert!(row.has_focus());
    assert!(row.interact_rect.contains_rect(row.rect), "{row:?}");
    assert!(row.rect.bottom() <= session.bounds("detail").top());
    let action = session.position_of("Add to list");
    assert!(session.bounds("detail").contains_rect(action));
}

#[test]
fn a_focused_row_stays_in_view_when_choosing_it_opens_another_folder() {
    let tree = sample::tree();
    let mut moved = 0;
    for row in 0..14 {
        let mut session = Session::with([420.0, 620.0], Motion::reduced());
        session.press(Key::Backspace);
        let divider = 1;
        for _ in 0..STOPS_BEFORE_ROWS + divider + row {
            session.press(Key::Tab);
        }
        let before = session.app.open_folder();
        moved += usize::from(session.press(Key::Enter) != before);
        session.settle();
        session.settle();
        let item = tree.largest_items(tree.root(), 14)[row];
        assert_eq!(session.selected().unwrap(), tree.path(item));
        let is_row = |rect: &Rect| rect.width() == 420.0 && rect.height() > 20.0;
        let outlines = session.outlines(INK);
        assert!(outlines.iter().any(is_row), "row {row}: {outlines:?}");
    }
    assert!(moved > 0);
}

#[test]
fn the_changed_tab_shows_the_whole_disk_and_greys_out_unrelated_blocks() {
    let mut session = Session::open();
    assert!(session.dimmed_blocks().is_empty());
    let tab = session.position_of("Changed").center();
    assert_eq!(session.click(tab), "/");
    session.settle();
    session.position_of("+20.2 GB");
    let is_date = |(text, _): &(String, Rect)| text.starts_with("Since the scan from 19 Dec");
    assert!(session.texts().iter().any(is_date));
    let listed: Vec<_> = session
        .texts()
        .into_iter()
        .filter(|(text, rect)| rect.left() > WIDE[0] - 372.0 && text.starts_with(['+', '−']))
        .map(|(text, _)| text)
        .collect();
    let expected = [
        "+20.2 GB",
        "+7.4 GB",
        "+4.6 GB",
        "+3.1 GB",
        "+2.9 GB",
        "−2.2 GB",
    ];
    assert_eq!(listed[..expected.len()], expected);

    let is_dimmed = |session: &Session, name: &str| {
        let label = session.block_label(name);
        let mut dimmed = session.dimmed_blocks().into_iter();
        dimmed.any(|block| block.contains(label))
    };
    session
        .app
        .zoom_to("/home/phagmaier/.local/share/Steam", session.time);
    session.settle();
    assert!(is_dimmed(&session, "Hades II"));
    assert!(!is_dimmed(&session, "Hollow Knight Silksong"));

    let largest = session.position_of("Largest").center();
    session.click(largest);
    session.settle();
    assert!(session.dimmed_blocks().is_empty());
    assert_eq!(session.app.open_folder(), HOME);
    session.click(session.position_of("Changed").center());
    assert_eq!(
        session.app.open_folder(),
        "/home/phagmaier/.local/share/Steam"
    );
}

#[test]
fn each_tab_keeps_its_selection_and_follows_a_missing_project_while_away() {
    let mut session = Session::with(WIDE, Motion::reduced());
    let project = format!("{HOME}/Projects/tern");
    let selected = format!("{project}/target");
    session.app.zoom_to(&project, 0.0);
    session.settle();
    session.app.reveal(&selected);
    session.click(session.position_of("Changed").center());
    session.settle();
    assert_eq!(session.selected(), None);
    session.app.reveal("/var");
    let changed = session.selected().unwrap();
    session.click(session.position_of("Largest").center());
    assert_eq!(session.app.open_folder(), project);
    assert_eq!(session.selected().as_deref(), Some(selected.as_str()));
    session.click(session.position_of("Changed").center());
    assert_eq!(session.selected(), Some(changed));

    let tree = sample::tree();
    let (without, _) = tree.after(
        &[disktree::tree::Move {
            from: project,
            name_in_trash: None,
        }],
        &[],
        std::path::Path::new(HOME),
    );
    for tree in [without, tree] {
        session.app.show_update(Update {
            usage: sample::usage(&tree),
            tree: Arc::new(tree),
            saved_on: None,
            progress: Progress::Finished,
            comparison: Comparison::Missing,
            nix: Nix::Absent,
            notice: None,
            limits: None,
        });
    }
    session.settle();
    session.click(session.position_of("Largest").center());
    assert_eq!(session.app.open_folder(), format!("{HOME}/Projects"));
    assert_eq!(session.selected(), None);
}

#[test]
fn a_legend_choice_only_narrows_the_tab_highlights() {
    let mut session = Session::with(WIDE, Motion::reduced());
    session.app.show_changed(0.0);
    session
        .app
        .zoom_to("/home/phagmaier/.local/share/Steam", 0.0);
    session.settle();
    let hades = session.block_label("Hades II");
    let knight = session.block_label("Hollow Knight Silksong");
    session.click(knight);
    session.settle();
    let selected = session.selected().unwrap();
    let dimmed = |session: &Session, pos| session.dimmed_blocks().iter().any(|r| r.contains(pos));
    let choose = |session: &mut Session, name| {
        let button = session.position_of(name);
        session.click(button.center());
        session.settle();
    };
    choose(&mut session, "Apps & games");
    assert!(dimmed(&session, hades));
    assert!(!dimmed(&session, knight));
    choose(&mut session, "Media");
    assert!(dimmed(&session, hades) && dimmed(&session, knight));
    assert_eq!(session.selected(), Some(selected));
    assert_eq!(session.block_label("Hades II"), hades);
    choose(&mut session, "Media");
    assert!(!dimmed(&session, knight));
    choose(&mut session, "Media");
    choose(&mut session, "Largest");
    assert!(session.dimmed_blocks().is_empty());
}

#[test]
fn the_active_kind_stays_visible_inside_the_keyboard_focus_ring() {
    let mut session = Session::open();
    for _ in 0..3 {
        session.press(Key::Tab);
    }
    session.press(Key::Space);
    let label = session.position_of("Apps & games");
    let ring = session
        .outlines(INK)
        .into_iter()
        .find(|rect| rect.contains(label.center()))
        .unwrap();
    let active = session
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::LineSegment { points, stroke }
                if stroke.color == Color32::from_rgb(0xcd, 0x95, 0x4f)
                    && points[0].x < label.left()
                    && points[1].x > label.right() =>
            {
                Some(points[0].y + stroke.width / 2.0)
            }
            _ => None,
        })
        .unwrap();
    assert!(active > label.bottom() && active < ring.bottom() - 2.0);
    assert!(!session.dimmed_blocks().is_empty());
}

#[test]
fn help_owns_input_until_escape_and_returns_focus_to_the_previous_control() {
    let mut session = Session::with([720.0, 900.0], Motion::reduced());
    session.press(Key::ArrowRight);
    let selected = session.selected().unwrap();
    let divider = Id::unique("divider");
    session
        .ctx
        .memory_mut(|memory| memory.request_focus(divider));
    session.send(vec![Event::Text("?".into())]);
    session.settle();
    session.position_of("Keyboard shortcuts");
    session.position_of("Ctrl+F");
    assert!(!session.outlines(INK).is_empty());
    session.press(Key::Backspace);
    session.press(Key::ArrowRight);
    session.press(Key::Escape);
    assert!(
        !session
            .texts()
            .iter()
            .any(|(text, _)| text == "Keyboard shortcuts")
    );
    assert_eq!(session.ctx.memory(|memory| memory.focused()), Some(divider));
    assert_eq!(session.app.open_folder(), HOME);
    assert_eq!(session.selected(), Some(selected));
    assert!(session.app.cleanup_paths().is_empty());
}

#[test]
fn search_distinguishes_duplicate_names_and_reveals_the_choice_in_largest() {
    let mut session = Session::with(WIDE, Motion::reduced());
    session.app.zoom_to("/home/phagmaier/Videos", 0.0);
    session.app.show_changed(0.0);
    session.settle();
    session.click(session.position_of("Media").center());
    session.search("ArGe");
    let first = "/home/phagmaier/Projects/tern/target";
    let second = "/home/phagmaier/Projects/orbit-sim/target";
    assert!(session.position_of(first).top() < session.position_of(second).top());
    session.press(Key::ArrowDown);
    session.press(Key::Enter);
    assert_eq!(session.selected().as_deref(), Some(second));
    assert!(session.dimmed_blocks().is_empty());
    session.position_of("3 largest files in orbit-sim");
    session.click(session.position_of("Changed").center());
    assert_eq!(session.app.open_folder(), "/");
    assert_eq!(session.selected(), None);
}

#[test]
fn clicking_a_search_result_reveals_the_joined_folder() {
    let mut session = Session::with([720.0, 900.0], Motion::reduced());
    session.search("LOCAL");
    let joined = "/home/phagmaier/.local/share";
    session.click(session.position_of(joined).center());
    session.settle();
    assert_eq!(session.selected().as_deref(), Some(joined));
    session.position_of("Copy path");
    session.position_of("Open containing folder");
    assert_eq!(session.press(Key::Enter), joined);
}

#[test]
fn search_owns_text_keys_and_escape_restores_focus_without_navigating() {
    let mut session = Session::with([720.0, 900.0], Motion::reduced());
    session.press(Key::ArrowRight);
    let selection = session.selected();
    let divider = Id::unique("divider");
    session
        .ctx
        .memory_mut(|memory| memory.request_focus(divider));
    session.send(vec![]);
    session.search("Hades");
    for (key, text) in [(Key::Space, " "), (Key::Questionmark, "?")] {
        session.send(vec![
            Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
            Event::Text(text.into()),
        ]);
    }
    session.press(Key::Enter);
    session.position_of("No matches");
    session.press(Key::Backspace);
    session.position_of("/home/phagmaier/.local/share/Steam/Hades II");
    session.press(Key::Escape);
    assert_eq!(session.ctx.memory(|memory| memory.focused()), Some(divider));
    assert_eq!(session.app.open_folder(), HOME);
    assert_eq!(session.selected(), selection);
    assert!(session.app.cleanup_paths().is_empty());
}

#[test]
fn tabs_and_their_rows_work_from_the_keyboard() {
    let mut session = Session::with(WIDE, Motion::reduced());
    let changed_tab = STOPS_BEFORE_ROWS - 2;
    for _ in 0..changed_tab {
        session.press(Key::Tab);
    }
    assert_eq!(session.press(Key::Space), "/");
    session.position_of("+20.2 GB");
    for _ in changed_tab..=STOPS_BEFORE_ROWS {
        session.press(Key::Tab);
    }
    session.press(Key::Enter);
    let selected = session.selected().unwrap();
    assert!(selected.ends_with("Hollow Knight Silksong"), "{selected}");
}

#[test]
fn a_block_tells_how_much_it_changed() {
    let mut session = Session::with(WIDE, Motion::reduced());
    session
        .app
        .zoom_to("/home/phagmaier/.local/share/Steam", 0.0);
    session.settle();
    let texts = session.texts();
    let (_, block) = texts
        .iter()
        .find(|(text, _)| text == "Hollow Knight Silksong")
        .unwrap();
    session.send(vec![Event::PointerMoved(block.center())]);
    session.send(vec![]);
    let texts = session.texts();
    let is_change = |(text, _): &(String, Rect)| text.starts_with("+7.4 GB since 19 Dec");
    assert!(texts.iter().any(is_change), "{texts:?}");
}

#[test]
fn the_reclaim_tab_states_each_cost_and_leaves_docker_out_of_the_total() {
    let mut session = Session::with([1440.0, 3000.0], Motion::reduced());
    let tab = session.position_of("Reclaim").center();
    assert_eq!(session.click(tab), "/");
    session.settle();
    let panel: Vec<_> = session
        .texts()
        .into_iter()
        .filter(|(_, rect)| rect.left() > WIDE[0] - 372.0)
        .map(|(text, _)| text)
        .collect();
    let total = "34.2 GB";
    assert!(panel.contains(&total.to_owned()), "{panel:?}");
    let legend = session.texts();
    let estimate = legend
        .iter()
        .position(|(text, _)| text == "Potentially reclaimable");
    assert_eq!(legend[estimate.unwrap() + 1].0, total);
    for expected in [
        "Build folders, 9.3 GB",
        "tern/target",
        "Next build takes a few minutes",
        "photo-tools/node_modules",
        "Reinstalled with pnpm install",
        "Docker, 6.3 GB",
        "Shown only. Use docker image prune",
        "Can't be restored once the trash is emptied",
    ] {
        assert!(
            panel.contains(&expected.to_owned()),
            "{expected}: {panel:?}"
        );
    }

    let is_among = |blocks: Vec<Rect>, name: &str| {
        let label = session.block_label(name);
        blocks.iter().any(|block| block.contains(label))
    };
    for (name, is_striped, is_dimmed) in [
        ("registry", true, false),
        ("docker", false, false),
        ("Hades II", false, true),
    ] {
        assert_eq!(
            is_among(session.striped_blocks(), name),
            is_striped,
            "{name}"
        );
        assert_eq!(is_among(session.dimmed_blocks(), name), is_dimmed, "{name}");
    }

    session.click(session.position_of("tern/target").center());
    let selected = session.selected().unwrap();
    assert_eq!(selected, "/home/phagmaier/Projects/tern/target");
}

#[test]
fn the_nix_tab_opens_the_store_and_the_slider_says_what_each_choice_frees() {
    let mut session = Session::with([1440.0, 2000.0], Motion::reduced());
    let tab = session.position_of("Nix");
    let panel_left = WIDE[0] - 372.0;
    assert!(tab.left() > panel_left);
    assert_eq!(session.click(tab.center()), "/nix/store");
    session.settle();
    for expected in [
        "10.6 GB to free",
        "32.3 GB in the Nix store · 15 system generations",
        "Only in other generations",
        "Not used by anything",
        "Keep the newest 5, free 10.6 GB",
        "Includes 3.1 GB not used by anything",
        "Generation 212",
        "Running",
        "26 Dec, always kept",
        "19 Dec, always kept",
        "14 Oct",
    ] {
        session.position_of(expected);
    }
    assert_eq!(struck(&session), 10);
    let is_dimmed = |session: &Session, name: &str| {
        let label = session.block_label(name);
        let mut dimmed = session.dimmed_blocks().into_iter();
        dimmed.any(|block| block.contains(label))
    };
    assert!(!is_dimmed(&session, "Only in old generations"));
    assert!(!is_dimmed(&session, "Not used by anything"));
    assert!(is_dimmed(&session, "chromium"));

    for _ in 0..=STOPS_BEFORE_ROWS {
        session.press(Key::Tab);
    }
    assert!(session.outlines(INK).iter().any(is_slider));
    session.press(Key::ArrowRight);
    session.settle();
    session.position_of("Keep the newest 6, free 9.8 GB");
    let headline = session.position_of("9.8 GB to free");
    assert!(headline.bottom() < session.position_of("Only in other generations").top());
    for _ in 0..20 {
        session.press(Key::ArrowLeft);
    }
    session.settle();
    session.position_of("Keep the newest 2, free 12.5 GB");
    session.position_of("12.5 GB to free");
    assert_eq!(struck(&session), 13);
    for _ in 0..20 {
        session.press(Key::ArrowRight);
    }
    session.settle();
    session.position_of("Keep the newest 15, free 3.1 GB");
    session.position_of("3.1 GB to free");
    assert_eq!(struck(&session), 0);
    assert!(is_dimmed(&session, "Only in old generations"));
    assert_eq!(session.app.open_folder(), "/nix/store");
}

fn is_slider(outline: &Rect) -> bool {
    outline.left() > WIDE[0] - 372.0 && (outline.height() - 28.0).abs() < 0.1
}

fn struck(session: &Session) -> usize {
    session
        .texts()
        .into_iter()
        .filter(|(label, rect)| {
            label.starts_with("Generation ")
                && session.shapes.iter().any(|clipped| {
                    matches!(&clipped.shape, Shape::LineSegment { points, .. }
                if rect.contains(points[0]) && rect.contains(points[1]))
                })
        })
        .count()
}

#[test]
fn clicking_the_slider_chooses_and_clicking_a_generation_does_nothing() {
    let mut session = Session::with([1440.0, 2000.0], Motion::reduced());
    session.click(session.position_of("Nix").center());
    session.settle();
    let label = session.position_of("Keep the newest 5, free 10.6 GB");
    let slider = |x| pos2(x, label.bottom() + 8.0 + 10.0);
    session.click(slider(WIDE[0] - 21.0));
    session.settle();
    session.position_of("Keep the newest 15, free 3.1 GB");
    session.click(slider(label.left() + 1.0));
    session.settle();
    session.position_of("Keep the newest 2, free 12.5 GB");

    let place = session.app.open_folder();
    let row = session.position_of("Generation 198").center();
    assert_eq!(session.click(row), place);
    assert_eq!(session.selected(), None);
}

#[test]
fn the_old_packages_in_reclaim_lead_to_the_nix_tab() {
    let mut session = Session::with([1440.0, 3000.0], Motion::reduced());
    session.click(session.position_of("Reclaim").center());
    session.settle();
    let button = session.position_of("Choose generations").center();
    assert_eq!(session.click(button), "/nix/store");
    session.settle();
    session.position_of("Keep the newest 5, free 10.6 GB");
}

#[test]
fn reclaim_group_notes_state_consequences_in_full_at_both_widths() {
    for width in [1440.0, 720.0] {
        let mut session = Session::with([width, 3000.0], Motion::reduced());
        session.click(session.position_of("Reclaim").center());
        session.settle();
        let is_whole = |wanted: &str| {
            session.shapes.iter().any(|clipped| {
                matches!(&clipped.shape, Shape::Text(text)
                    if text.galley.text() == wanted && !text.galley.elided)
            })
        };
        for note in [
            "Rebuilding takes time and may download files",
            "Some data, like clipboard history, is lost",
            "Emptying the trash can't be undone",
            "Most apps rebuild it. Offline data can be lost",
        ] {
            assert!(is_whole(note), "{note} at {width}");
        }
    }
}

#[test]
fn a_new_theme_shows_when_the_window_regains_focus() {
    const HERMES: &str = include_str!("../fixtures/hermes-colors.toml");
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("colors.toml");
    std::fs::write(&file, HERMES).unwrap();
    let mut session = Session::open();
    session.app = App::sample(&session.ctx)
        .with_motion(Motion::reduced())
        .following_theme(&session.ctx, file.clone());
    session.app.reveal(&format!("{HOME}/Projects"));
    session.settle();
    let place = (session.app.open_folder(), session.selected());
    assert!(place.1.is_some());
    assert_eq!(session.outlines(RED).len(), 1);

    let orange = Color32::from_rgb(0xff, 0x88, 0x00);
    std::fs::write(&file, HERMES.replace("#ff4a3d", "#ff8800")).unwrap();
    session.settle();
    assert_eq!(session.outlines(RED).len(), 1);
    session.send(vec![Event::WindowFocused(true)]);
    session.settle();
    assert!(session.outlines(RED).is_empty());
    assert_eq!(session.outlines(orange).len(), 1);
    assert_eq!((session.app.open_folder(), session.selected()), place);

    std::fs::remove_file(&file).unwrap();
    session.send(vec![Event::WindowFocused(true)]);
    session.settle();
    assert_eq!(session.outlines(RED).len(), 1);
}

#[test]
fn removing_the_selected_item_clears_the_selection() {
    let mut session = Session::with(WIDE, Motion::reduced());
    let target = format!("{HOME}/Projects/tern/target");
    session.app.zoom_to(HOME, 0.0);
    session.settle();
    session.app.reveal(&target);
    session.settle();
    assert_eq!(session.selected().as_deref(), Some(target.as_str()));
    let folder = session.app.open_folder();

    let (tree, _) = sample::tree().after(
        &[disktree::tree::Move {
            from: target,
            name_in_trash: None,
        }],
        &[],
        std::path::Path::new(HOME),
    );
    session.app.show_update(Update {
        usage: sample::usage(&tree),
        tree: Arc::new(tree),
        saved_on: None,
        progress: Progress::Finished,
        comparison: Comparison::Missing,
        nix: Nix::Absent,
        notice: None,
        limits: None,
    });
    session.settle();
    assert_eq!(session.app.open_folder(), folder);
    assert_eq!(session.selected(), None);
}
