# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: DT-005
- Last done: DT-004
- To try a real scan without installing the module, build with `cargo build --release --workspace --examples` and pass `scanner/run-with-access.sh` to the `scan_report`, `zoom_frames` or `launch_time` example. These replace the saved scan in `~/.local/state/disktree` unless `XDG_STATE_HOME` points elsewhere. The module's own check is `nix build .#checks.x86_64-linux.module`.

## M2 — Useful to browse

- [ ] DT-005 — Largest tab, details, hover and full keyboard control
  - Spec: Look and layout
  - The panel's space is already reserved, beside the map or under it below 1000 px. Still missing from DT-001's shell: reduced motion (eframe doesn't report the desktop's setting), a path bar that copes with paths wider than the map, and header text that doesn't overlap below about 735 px while refreshing (650 px otherwise).
  - Nothing can be selected yet, so DT-004 could only keep the open folder through a refresh. Keep the selection too, falling back as the open folder does.
  - The scanner doesn't send listed sizes yet; the detail panel needs them. Adding them to saved scans needs a new `VERSION` in `src/scan/store.rs`.
  - Zooming real data averaged 60.6 fps, but 22 of 999 frames took over 20 ms (worst 67 ms) where sample data had none. Find the cause before adding more to each frame.
  - Done when: every map action works from the keyboard with visible focus, and selecting a list row reveals it on the map.

- [ ] DT-006 — Changed tab
  - Spec: Changed
  - Only `latest.scan` is kept so far (`src/scan/store.rs`, about 53 MB on `nix-desktop`). It records its start time and whether it was limited; limited scans count sizes before compression, so comparing one with a full scan would show false growth.
  - Done when: fixtures with added, grown, shrunk and deleted items list the right amounts; opening twice in a day keeps the older comparison; and scans past 30 days are removed.

- [ ] DT-007 — Kinds and the Reclaim tab
  - Spec: Look and layout, Reclaim · Depends on: DT-005
  - `src/kinds.rs` colours by a short list of known folders; everything else in the home folder counts as apps.
  - Done when: a `target` folder with no project marker is not offered; each entry states its cost; and Docker is shown but not counted.

- [ ] DT-008 — Nix tab
  - Spec: Nix · Depends on: DT-005
  - Done when: a fixture where two old generations share a package proves the slider counts the set correctly, and protected generations can't be chosen.

## M3 — Safe cleanup

- [ ] DT-009 — Write the deletion safety tests for the user to review
  - Spec: Cleanup · Depends on: DT-007
  - Done when: each refusal, changed-item, failure and hold-to-confirm rule has a failing test named in plain language, run only against temporary folders, and the user has approved the list.

- [ ] DT-010 — Cleanup list, review screen, trash, undo and empty trash
  - Spec: Cleanup · Depends on: DT-009
  - Done when: DT-009's file tests pass and other file managers can restore what was trashed.

- [ ] DT-011 — Remove old generations
  - Spec: Nix, Cleanup · Depends on: DT-008, DT-010
  - Done when: tests cover the exact commands without running them, cancelling the password prompt changes nothing, and one real cleanup, run with the user's approval, frees the promised amount to within 2%.

- [ ] DT-012 — Review everything that can delete or has extra access
  - Range: the commit before DT-009..the commit completing DT-011, plus the scanner from DT-003
  - Check that no path skips the review screen, that no reviewed item can be swapped before it is moved, and that the scanner can't be made to write, run a program or read file contents.

## M4 — Replace the old app (outline)

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Outcomes: live Hermes theme colours, icon and desktop entry, swap in Hermes on `nix-desktop`, then `nix-laptop` after asking the user as Hermes requires.
