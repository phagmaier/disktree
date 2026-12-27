# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: DT-011
- Last done: DT-010
- To try a real scan without installing the module, build with `cargo build --release --workspace --bins --examples` and pass `scanner/run-with-access.sh` to the `scan_report`, `zoom_frames` or `launch_time` example. These add to the saved scans in `~/.local/state/disktree` unless `XDG_STATE_HOME` points elsewhere. The module's own check is `nix build .#checks.x86_64-linux.module`.

## M3 — Safe cleanup

- [ ] DT-011 — Remove old generations
  - Spec: Nix, Cleanup · Depends on: DT-008, DT-010
  - `nix::Store::removed` gives the generations a choice removes and never includes a protected one. Its figures date from the start of the last scan, so read `Installed` again before acting: a rebuild or a newly opened program changes them.
  - The Nix tab has no add button yet. The new action belongs in `cleaner::Action` and gets its own section and `HoldButton` in `src/review.rs`; the header button and `CleanupList` only count files so far.
  - With every generation kept, the slider still shows what nothing uses. Decide whether that alone can be collected.
  - Done when: tests cover the exact commands without running them, cancelling the password prompt changes nothing, and one real cleanup, run with the user's approval, frees the promised amount to within 2%.

- [ ] DT-012 — Review everything that can delete or has extra access
  - Range: the commit before DT-009..the commit completing DT-011, plus the scanner from DT-003
  - `App::acting_in` is what lets a window remove anything. Only `src/main.rs` calls it with the real home; tests use temporary ones, and the examples never call it.
  - Check that no path skips the review screen, that no reviewed item can be swapped before it is moved, and that the scanner can't be made to write, run a program or read file contents.

## M4 — Replace the old app (outline)

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Outcomes: live Hermes theme colours, icon and desktop entry, swap in Hermes on `nix-desktop`, then `nix-laptop` after asking the user as Hermes requires.
