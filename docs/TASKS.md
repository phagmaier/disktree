# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: detail M4 with `to-tasks`, then start its first task.
- Last done: DT-018. It reviewed `485debe`..`31b0cdb`; review M4 from the commit completing DT-018.
- At the user's next cleanup, if they remove generations twice within five minutes, check that the second removal asks for the password again. Don't remove generations just to test this.
- To try a real scan without installing the module, build with `cargo build --release --workspace --bins --examples` and pass `scanner/run-with-access.sh` to the `scan_report`, `zoom_frames` or `launch_time` example. These add to the saved scans in `~/.local/state/disktree` unless `XDG_STATE_HOME` points elsewhere. The module's own check is `nix build .#checks.x86_64-linux.module`.
- For visual work use `App::sample` and `fixtures/sample.json`, and measure native captures. Hyprland tiles the window, so make it floating to get a real 1440×900. It gets no frames on a hidden workspace. For cleanup use temporary homes and the fake Nix machine in `tests/review.rs`, never real files, generations or garbage collection.

## M4 — Replace the old app (outline)

Detail this outline with `to-tasks` before implementing it. Recheck contrast with live Hermes colours.

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Outcomes: live Hermes theme colours, icon and desktop entry, swap in Hermes on `nix-desktop`, then `nix-laptop` after asking the user as Hermes requires.
