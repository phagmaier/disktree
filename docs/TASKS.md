# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: M4 — detail the outline with `to-tasks` before implementing it.
- Last done: DT-012. Reviewed `74086925979aac5e5d55c05854e3bb711eab01a6..0c6b1fe26201301fcd4a1154fdaea2334a8a30ab`, plus the scanner from `128a2af3954637e43e5c07f4364c0e8fbad94c0f` through the same tip.
- At the user's next cleanup, if they remove generations twice within five minutes, check that the second removal asks for the password again. Don't remove generations just to test this.
- To try a real scan without installing the module, build with `cargo build --release --workspace --bins --examples` and pass `scanner/run-with-access.sh` to the `scan_report`, `zoom_frames` or `launch_time` example. These add to the saved scans in `~/.local/state/disktree` unless `XDG_STATE_HOME` points elsewhere. The module's own check is `nix build .#checks.x86_64-linux.module`.

## M4 — Replace the old app (outline)

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Outcomes: live Hermes theme colours, icon and desktop entry, swap in Hermes on `nix-desktop`, then `nix-laptop` after asking the user as Hermes requires.
