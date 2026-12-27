# disktree

A disk usage app for the user's two NixOS machines, replacing the packaged `disktree`. Read [docs/SPEC.md](docs/SPEC.md) for intended behavior. Hermes (`~/Hermes`) installs it on both from this repository's GitHub `main`: push, then run `nix flake update disktree` there.

- Never point deletion code, manual or automated, at real user files. Use temporary folders, because a bug here destroys data.
- Ask before running anything that removes Nix generations or collects garbage on the live system; neither can be undone.
- `sudo` needs no password on these machines, so it doesn't count as the user's confirmation.
- The desktop's disk is a spinning drive. Don't run disk benchmarks in parallel, since they slow each other and spoil the timings.
- Build and test inside `nix develop`, which supplies SQLite. The module's own check is `nix build .#checks.x86_64-linux.module`; stage new files first so Nix sees them.
- To time a real scan, build `cargo build --release --examples` and pass `/run/wrappers/bin/disktree-scan` to the `scan_report`, `zoom_frames` or `launch_time` example, or `scanner/run-with-access.sh` for an uninstalled scanner. Point `XDG_STATE_HOME` at a temporary folder, or they add to the user's saved scans.
- For visual work use `App::sample` and `fixtures/sample.json`, and measure native captures. Hyprland tiles the window, so make it floating to get a real 1440×900. It gets no frames on a hidden workspace. For cleanup use temporary homes and the fake Nix machine in `tests/review.rs`.
- `fixtures/hermes-colors.toml` is a copy of the published theme. If Hermes changes its palette, update the copy and the built-in values together.
