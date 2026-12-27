# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: DT-018
- Last done: DT-017.
- At the user's next cleanup, if they remove generations twice within five minutes, check that the second removal asks for the password again. Don't remove generations just to test this.
- To try a real scan without installing the module, build with `cargo build --release --workspace --bins --examples` and pass `scanner/run-with-access.sh` to the `scan_report`, `zoom_frames` or `launch_time` example. These add to the saved scans in `~/.local/state/disktree` unless `XDG_STATE_HOME` points elsewhere. The module's own check is `nix build .#checks.x86_64-linux.module`.

## M3.5 — Refine the native UI

Keep Blocks and Graphite. The revised spec takes precedence over the HTML prototype. Use `App::sample` and `fixtures/sample.json` for visual work. For cleanup use temporary homes and the fake Nix machine in `tests/review.rs`, never real files, generations or garbage collection.

- [ ] DT-018 — Review the complete native UI before M4
  - Range: `485debe`..the commit completing DT-017. Record the exact end revision when reviewed.
  - Inspect native captures at 1440×900 and 720×900, not just the prototype. Measure selection contrast, bounds and visible rows. Hyprland tiles the window, so make it floating to get a real 1440×900. Check all tabs, a narrow resize, long names, empty and limited scans, reduced motion and keyboard focus.
  - Follow a selection through tab changes, filtering, search, refresh and review. Check that stale paths cannot redirect actions, shortcuts never bypass review, and feedback and Undo remain visible without obscuring controls. Resolve findings before moving to M4.
  - Decide whether opening the review should already check trash folders for contents of another account's. Today such an item counts as emptiable until the first attempt refuses it, and again after reopening.

## M4 — Replace the old app (outline)

After DT-018, detail this outline with `to-tasks` before implementing it. Recheck contrast with live Hermes colours.

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Outcomes: live Hermes theme colours, icon and desktop entry, swap in Hermes on `nix-desktop`, then `nix-laptop` after asking the user as Hermes requires.
