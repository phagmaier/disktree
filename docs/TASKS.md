# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: DT-012
- Last done: DT-011
- To try a real scan without installing the module, build with `cargo build --release --workspace --bins --examples` and pass `scanner/run-with-access.sh` to the `scan_report`, `zoom_frames` or `launch_time` example. These add to the saved scans in `~/.local/state/disktree` unless `XDG_STATE_HOME` points elsewhere. The module's own check is `nix build .#checks.x86_64-linux.module`.

## M3 — Safe cleanup

- [ ] DT-012 — Review everything that can delete or has extra access
  - Range: the commit before DT-009..the commit completing DT-011, plus the scanner from DT-003
  - `App::acting_in` is what lets a window remove anything. Only `src/main.rs` calls it with the real home; tests use temporary ones, and the examples never call it.
  - Not yet seen on a real machine: that a second generation removal within five minutes asks for the password again. Check it at the user's next cleanup; don't remove generations just for this.
  - `App::managing` does the same for generations and the Nix store. Only `src/main.rs` passes it `ThisMachine`; tests use a fake that runs nothing.
  - Check that no path skips the review screen, that no reviewed item can be swapped before it is moved, and that the scanner can't be made to write, run a program or read file contents.

## M4 — Replace the old app (outline)

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Outcomes: live Hermes theme colours, icon and desktop entry, swap in Hermes on `nix-desktop`, then `nix-laptop` after asking the user as Hermes requires.
