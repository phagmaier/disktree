# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: DT-020.
- Last done: DT-019. DT-018 reviewed `485debe`..`31b0cdb`; review M4 from the commit completing DT-018.
- `fixtures/hermes-colors.toml` is a copy of the published theme. If Hermes changes its palette, update the copy and the built-in values together.
- At the user's next cleanup, if they remove generations twice within five minutes, check that the second removal asks for the password again. Don't remove generations just to test this.
- To try a real scan without installing the module, build with `cargo build --release --workspace --bins --examples` and pass `scanner/run-with-access.sh` to the `scan_report`, `zoom_frames` or `launch_time` example. These add to the saved scans in `~/.local/state/disktree` unless `XDG_STATE_HOME` points elsewhere. The module's own check is `nix build .#checks.x86_64-linux.module`.
- For visual work use `App::sample` and `fixtures/sample.json`, and measure native captures. Hyprland tiles the window, so make it floating to get a real 1440×900. It gets no frames on a hidden workspace. For cleanup use temporary homes and the fake Nix machine in `tests/review.rs`, never real files, generations or garbage collection.

## M4 — Replace the old app

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Hermes is `~/Hermes`; read its `AGENTS.md` before editing it.

### DT-020 — Icon and desktop entry

Install `disktree.desktop` and a scalable icon from the package. Likely files: `flake.nix`, `assets`, `nix/test.nix`.

- `desktop-file-validate` passes, the entry runs `disktree`, and its `StartupWMClass` matches `APP_ID`. It must not claim `inode/directory` or offer arguments the app doesn't take.
- The icon is readable at 16, 32 and 128 px on the Graphite surface.
- The module test finds both files in the system profile.

### DT-021 — Review M4 before installing it

Review from the commit completing DT-018. The risk across tasks is a theme or packaging change that hides destructive or selected states, or that alters the scanner's access.

### DT-022 — Swap in Hermes on `nix-desktop`

Needs: the user's approval to push this repository, because Hermes takes it from GitHub. Depends on DT-021.

- Add the flake input, enable `programs.disktree` for both hosts and drop `disktree` from `home/phagmaier/apps.nix`. Follow Hermes's verification and activation rules.
- Only one `disktree` is on PATH and in the launcher, with its icon. The installed scanner completes a full scan.
- Recheck on the installed app: saved map within one second, refresh within 35 seconds, and no process left after closing.

### DT-023 — Swap on `nix-laptop`

Blocked: ask the user before activating there, as Hermes requires. Depends on DT-022.

- The same checks pass, except the desktop's timings. Then retire this list.
