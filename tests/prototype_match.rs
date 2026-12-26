use std::collections::HashMap;

use disktree::{layout::Layout, sample};
use eframe::egui::vec2;
use serde::Deserialize;

#[derive(Deserialize)]
struct Reference {
    stage: [f32; 4],
    views: HashMap<String, Vec<ReferenceCell>>,
}

#[derive(Deserialize)]
struct ReferenceCell {
    id: String,
    depth: usize,
    open: bool,
    g: [f32; 4],
}

#[test]
fn blocks_match_the_prototype_in_every_captured_view() {
    let reference: Reference =
        serde_json::from_str(include_str!("../fixtures/prototype-cells.json")).unwrap();
    let [left, top, right, bottom] = reference.stage;
    let tree = sample::tree();
    assert_eq!(reference.views.len(), 4);
    for (path, expected) in &reference.views {
        let focus = tree.find(path).unwrap();
        let layout = Layout::new(&tree, focus, vec2(right - left, bottom - top));
        assert_eq!(layout.cells.len(), expected.len(), "block count in {path}");
        for cell in expected {
            let id = tree.find(&cell.id).unwrap();
            let actual = layout
                .get(id)
                .unwrap_or_else(|| panic!("{} is missing", cell.id));
            assert_eq!(
                (actual.depth, actual.open),
                (cell.depth, cell.open),
                "{}",
                cell.id
            );
            let rect = actual.rect;
            for (ours, theirs) in [rect.left(), rect.right(), rect.top(), rect.bottom()]
                .into_iter()
                .zip(cell.g)
            {
                assert!(
                    (ours - theirs).abs() < 0.01,
                    "{}: {rect:?} is not {:?}",
                    cell.id,
                    cell.g
                );
            }
        }
    }
}
