# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: DT-013
- Last done: DT-012. Reviewed `74086925979aac5e5d55c05854e3bb711eab01a6..0c6b1fe26201301fcd4a1154fdaea2334a8a30ab`, plus the scanner from `128a2af3954637e43e5c07f4364c0e8fbad94c0f` through the same tip.
- At the user's next cleanup, if they remove generations twice within five minutes, check that the second removal asks for the password again. Don't remove generations just to test this.
- To try a real scan without installing the module, build with `cargo build --release --workspace --bins --examples` and pass `scanner/run-with-access.sh` to the `scan_report`, `zoom_frames` or `launch_time` example. These add to the saved scans in `~/.local/state/disktree` unless `XDG_STATE_HOME` points elsewhere. The module's own check is `nix build .#checks.x86_64-linux.module`.

## M3.5 — Refine the native UI

Keep Blocks and Graphite. The revised spec takes precedence over the HTML prototype. Use `App::sample` and `fixtures/sample.json` for visual work. For cleanup use temporary homes and the fake Nix machine in `tests/review.rs`, never real files, generations or garbage collection.

- [ ] DT-013 — Visual polish
  - Spec: Look and layout, Acceptance. Files: `src/map.rs`, `src/text.rs`, `src/theme.rs`, `src/stripes.rs`, `src/panel.rs`.
  - Red selection alone blends into the category fills. Add a contrasting inner edge and a selected-row marker distinct from hover and focus. Soften the palette and stripes, drop redundant row rules and scale labels from name and size down to no text rather than tiny fragments.
  - Check: measure selection contrast on every kind in a native capture, including striped and hollow examples. Try long filenames with extensions, small tiles and a hovered row different from the selected one. Check `tests/navigation.rs`, the text fitting tests and `tests/prototype_match.rs` for unchanged map geometry.

- [ ] DT-014 — Layout and density
  - Spec: Look and layout, Acceptance. Files: `src/app.rs`, `src/app/cleaning.rs`, `src/format.rs`, `src/panel.rs`, `src/path_bar.rs`.
  - Show precise low free space, percentage used, a distinct free segment and compact empty cleanup state. Lead each tab with its useful figure. Collapse unselected details without losing folder actions; show the selected item's share. Compact the narrow header and make the stacked divider adjustable by pointer and keyboard.
  - Check: `tests/scan_window.rs`, `tests/navigation.rs` and native bounds at both acceptance sizes and either side of 1000 px. Cover 400 MB free, wrapped scan notices, long paths, expanding details, divider limits and resizing. Verify the Nix headline follows the slider and trash or Undo remains reachable with an empty list.

- [ ] DT-015 — Navigation and interaction
  - Spec: Navigation and file discovery, Scanning, Cleanup. Uses the DT-014 header. Files: `src/app.rs`, `src/map.rs`, `src/tabs.rs`, `src/scan/mod.rs`, `src/app/cleaning.rs`.
  - Remember each tab's location and selection, add temporary kind highlighting and shortcut help, and let Refresh start a single new scan with visible progress. Keep list choices and Undo valid across scans; don't replay earlier cleanup against newly created paths.
  - Check: `tests/navigation.rs`, `tests/scan_window.rs` and the scan/cleanup cases in `tests/review.rs`. Switch tabs from a selected project, refresh while away and remove its folder in the fixture. Verify fallback to a surviving parent, combined tab and legend highlighting, help dismissal and focus return. Try repeat refresh, opening review mid-scan, limited results and closing during refresh.

- [ ] DT-016 — File discovery
  - Spec: Navigation and file discovery, Acceptance. Uses DT-014 details and DT-015 navigation. Files: `src/app.rs`, `src/tree.rs`, `src/panel.rs`, `src/map.rs`.
  - Add Ctrl+F and its help entry, keyboard and pointer result selection, Copy path and Open containing folder. Search the displayed tree, not the filesystem. Keep typing responsive on large scans; discard obsolete results on query or scan changes.
  - Check: `tests/navigation.rs` and `tests/scan_window.rs` with duplicate filenames, a joined folder, a hashed store path, no match and a disappearing result. Confirm Escape restores focus and typing spaces or `?` doesn't affect the map or cleanup. In the native app copy a full path and open a temporary file's parent, including spaces in the name. Check missing folders and unavailable actions on Other.

- [ ] DT-017 — Cleanup experience
  - Spec: Reclaim, Nix, Cleanup. Uses the DT-014 header and panel. Files: `src/reclaim.rs`, `src/app.rs`, `src/panel.rs`, `src/app/cleaning.rs`, `src/review.rs`, `src/hold.rs`.
  - Replace blanket safety promises with specific consequences. Separate immediate and deferred estimates, distinguish reversible and permanent holds and keep results and Undo in view on long reviews. Leave deletion rules, checks and the 1.5-second hold intact.
  - Check: `tests/review.rs`, `tests/hold.rs` and Reclaim cases in `tests/navigation.rs`. Mix refused items, existing trash, queued moves and a Nix choice. Check totals before and after a move, scroll to the last row, undo, and exercise cancelled holds, partial failure and busy-state keyboard and pointer guards.

- [ ] DT-018 — Review the complete native UI before M4
  - Range: `485debe`..the commit completing DT-017. Record the exact end revision when reviewed.
  - Inspect native captures at 1440×900 and 720×900, not just the prototype. Measure selection contrast, bounds and visible rows. Check all tabs, a narrow resize, long names, empty and limited scans, reduced motion and keyboard focus.
  - Follow a selection through tab changes, filtering, search, refresh and review. Check that stale paths cannot redirect actions, shortcuts never bypass review, and feedback and Undo remain visible without obscuring controls. Resolve findings before moving to M4.

## M4 — Replace the old app (outline)

After DT-018, detail this outline with `to-tasks` before implementing it. Recheck contrast with live Hermes colours.

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Outcomes: live Hermes theme colours, icon and desktop entry, swap in Hermes on `nix-desktop`, then `nix-laptop` after asking the user as Hermes requires.
