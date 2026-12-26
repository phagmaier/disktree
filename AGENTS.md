# disktree

A disk usage app for the user's two NixOS machines, replacing the packaged `disktree`. Read [docs/SPEC.md](docs/SPEC.md) for intended behavior and [docs/TASKS.md](docs/TASKS.md) for the next task.

- Never point deletion code, manual or automated, at real user files. Use temporary folders, because a bug here destroys data.
- Ask before running anything that removes Nix generations or collects garbage on the live system; neither can be undone.
- `sudo` needs no password on these machines, so it doesn't count as the user's confirmation.
- The desktop's disk is a spinning drive. Don't run disk benchmarks in parallel, since they slow each other and spoil the timings.
