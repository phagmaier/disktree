# Remove generations with run0

Accepted 2026-12-26 under the user's delegation of technical choices.

Deleting a system generation needs root, and the spec requires a polkit password every time. The app runs two commands:

1. `run0 --reset-timestamp --chdir=/ nix-env --profile /nix/var/nix/profiles/system --delete-generations <numbers>`
2. `nix-store --gc`, as the user. Nix's daemon collects for any user, so this needs no second prompt. It runs only if the first command succeeds.

**Why not pkexec.** NixOS no longer installs its setuid wrapper unless `security.polkit.enablePkexecWrapper` is on, and it is off on `nix-desktop`. `run0` uses the same prompt without a setuid program.

**Why `--reset-timestamp`.** polkit remembers an approval for five minutes and accepts it from any process with the same parent, so a second cleanup from the same window would skip the password. The option needs systemd 262. On an older version the command fails and nothing is removed.

**Why not `nix-collect-garbage`.** It chooses generations by age or removes all old ones, including ones the app protects.

**Consequences.**

- Unused packages can be collected without removing a generation. That needs no password, because Nix allows it to any user.
- The boot menu keeps listing removed generations until the next rebuild. The review screen says so. Rewriting the menu would mean running a second command as root, which could also change the default entry.
- Closing the window stops the collection, leaving the rest as unused packages, and no further command starts. It ends `run0` too, but systemd runs the deletion itself, so one whose password was accepted can still finish.
