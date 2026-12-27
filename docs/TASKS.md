# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: DT-022.
- Last done: DT-021. It reviewed `afb61aa`..`1860a6c` and found no defects.
- `fixtures/hermes-colors.toml` is a copy of the published theme. If Hermes changes its palette, update the copy and the built-in values together.
- At the user's next cleanup, if they remove generations twice within five minutes, check that the second removal asks for the password again. Don't remove generations just to test this.
- To try a real scan without installing the module, build with `cargo build --release --workspace --bins --examples` and pass `scanner/run-with-access.sh` to the `scan_report`, `zoom_frames` or `launch_time` example. These add to the saved scans in `~/.local/state/disktree` unless `XDG_STATE_HOME` points elsewhere. The module's own check is `nix build .#checks.x86_64-linux.module`.
- For visual work use `App::sample` and `fixtures/sample.json`, and measure native captures. Hyprland tiles the window, so make it floating to get a real 1440×900. It gets no frames on a hidden workspace. For cleanup use temporary homes and the fake Nix machine in `tests/review.rs`, never real files, generations or garbage collection.

## M4 — Replace the old app

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Hermes is `~/Hermes`; read its `AGENTS.md` before editing it.

### DT-022 — Swap in Hermes on `nix-desktop`

The user approved pushing this repository on 2026-12-27.

- Add the flake input, enable `programs.disktree` for both hosts and drop `disktree` from `home/phagmaier/apps.nix`. Follow Hermes's verification and activation rules.
- Only one `disktree` is on PATH and in the launcher, with its icon. The installed scanner completes a full scan.
- Recheck on the installed app: saved map within one second, refresh within 35 seconds, and no process left after closing.

### DT-023 — Swap on `nix-laptop`

The user approved activating there on 2026-12-27. Depends on DT-022.

- The same checks pass, except the desktop's timings. Then retire this list.
