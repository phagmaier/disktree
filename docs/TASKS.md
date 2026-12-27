# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: DT-008
- Last done: DT-007
- To try a real scan without installing the module, build with `cargo build --release --workspace --bins --examples` and pass `scanner/run-with-access.sh` to the `scan_report`, `zoom_frames` or `launch_time` example. These add to the saved scans in `~/.local/state/disktree` unless `XDG_STATE_HOME` points elsewhere. The module's own check is `nix build .#checks.x86_64-linux.module`.

## M2 — Useful to browse

- [ ] DT-008 — Nix tab
  - Spec: Nix, Reclaim
  - A new tab goes in `src/tabs.rs`, its rows in a `Listing` in `src/panel.rs`, and its greying in `Highlight` (`src/changes.rs`), which `App::switch_to` sets.
  - The Reclaim tab already has an "Old Nix packages" group, filled only by the sample. Mark real packages with `Reclaim::OldPackages` and `Reclaim::UnusedPackages`, and link the group to the Nix tab.
  - Done when: a fixture where two old generations share a package proves the slider counts the set correctly, and protected generations can't be chosen.

## M3 — Safe cleanup

- [ ] DT-009 — Write the deletion safety tests for the user to review
  - Spec: Cleanup · Depends on: DT-007
  - Done when: each refusal, changed-item, failure and hold-to-confirm rule has a failing test named in plain language, run only against temporary folders, and the user has approved the list.

- [ ] DT-010 — Cleanup list, review screen, trash, undo and empty trash
  - Spec: Cleanup · Depends on: DT-009
  - The map ignores Space until there is a list to add to. Its spoken description (`Map::describe`) leaves Space out too, and the details have no add button yet.
  - `Tree` paths aren't always the folder to act on: a joined block such as `target/debug` names only the innermost folder, and names that aren't valid UTF-8 are altered.
  - Removing one of two folders that share data, such as the pnpm store and a `node_modules`, frees less than its listed size.
  - Done when: DT-009's file tests pass and other file managers can restore what was trashed.

- [ ] DT-011 — Remove old generations
  - Spec: Nix, Cleanup · Depends on: DT-008, DT-010
  - Done when: tests cover the exact commands without running them, cancelling the password prompt changes nothing, and one real cleanup, run with the user's approval, frees the promised amount to within 2%.

- [ ] DT-012 — Review everything that can delete or has extra access
  - Range: the commit before DT-009..the commit completing DT-011, plus the scanner from DT-003
  - Check that no path skips the review screen, that no reviewed item can be swapped before it is moved, and that the scanner can't be made to write, run a program or read file contents.

## M4 — Replace the old app (outline)

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Outcomes: live Hermes theme colours, icon and desktop entry, swap in Hermes on `nix-desktop`, then `nix-laptop` after asking the user as Hermes requires.
