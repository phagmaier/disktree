# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: DT-009
- Last done: DT-008
- To try a real scan without installing the module, build with `cargo build --release --workspace --bins --examples` and pass `scanner/run-with-access.sh` to the `scan_report`, `zoom_frames` or `launch_time` example. These add to the saved scans in `~/.local/state/disktree` unless `XDG_STATE_HOME` points elsewhere. The module's own check is `nix build .#checks.x86_64-linux.module`.

## M3 — Safe cleanup

- [ ] DT-009 — Write the deletion safety tests for the user to review
  - Spec: Cleanup · Depends on: DT-007
  - Done when: each refusal, changed-item, failure and hold-to-confirm rule has a failing test named in plain language, run only against temporary folders, and the user has approved the list.
  - Written in `tests/cleanup.rs` (22) and `tests/hold.rs` (11) against do-nothing versions of `src/cleanup.rs` and `src/hold.rs`. They are marked `#[ignore = "DT-010"]` so the normal checks stay green; run them with `cargo test --test cleanup --test hold -- --ignored`.
  - Blocked: does the user approve the list, and should single items inside `.ssh` and `.gnupg` be refused too? The spec refuses only the folders themselves.

- [ ] DT-010 — Cleanup list, review screen, trash, undo and empty trash
  - Spec: Cleanup · Depends on: DT-009
  - The map ignores Space until there is a list to add to. Its spoken description (`Map::describe`) leaves Space out too, and neither the details nor the Nix tab has an add button yet.
  - `Tree` paths aren't always the folder to act on: a joined block such as `target/debug` names only the innermost folder, and names that aren't valid UTF-8 are altered.
  - Removing one of two folders that share data, such as the pnpm store and a `node_modules`, frees less than its listed size.
  - Remove the `ignore` marks from DT-009's tests, and give the flake's package `btrfs-progs` and `util-linux` as `nativeCheckInputs`: the tests make real subvolumes and private mounts, which the Nix build sandbox allows.
  - DT-009 has no screen to test. Still to cover here: only the review screen can start an action, and while one runs the map, the tabs, the Keep buttons and every other hold button are disabled.
  - Emptying the trash meets read-only folders, such as the Go modules Reclaim offers, whose contents can't be removed until the folder is made writable.
  - Done when: DT-009's tests pass and other file managers can restore what was trashed.

- [ ] DT-011 — Remove old generations
  - Spec: Nix, Cleanup · Depends on: DT-008, DT-010
  - `nix::Store::removed` gives the generations a choice removes and never includes a protected one. Its figures date from the start of the last scan, so read `Installed` again before acting: a rebuild or a newly opened program changes them.
  - With every generation kept, the slider still shows what nothing uses. Decide whether that alone can be collected.
  - Done when: tests cover the exact commands without running them, cancelling the password prompt changes nothing, and one real cleanup, run with the user's approval, frees the promised amount to within 2%.

- [ ] DT-012 — Review everything that can delete or has extra access
  - Range: the commit before DT-009..the commit completing DT-011, plus the scanner from DT-003
  - Check that no path skips the review screen, that no reviewed item can be swapped before it is moved, and that the scanner can't be made to write, run a program or read file contents.

## M4 — Replace the old app (outline)

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Outcomes: live Hermes theme colours, icon and desktop entry, swap in Hermes on `nix-desktop`, then `nix-laptop` after asking the user as Hermes requires.
