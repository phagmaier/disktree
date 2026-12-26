# disktree tasks

Spec: [SPEC.md](SPEC.md)

## Status

- Next: DT-001, waiting only for the user to judge its text and motion
- Last done: none

## M1 — Prove the look and the speed

DT-001 and DT-002 don't depend on each other. Both can overturn a decision, so they come before everything else.

- [ ] DT-001 — Draw the Blocks map from sample data in a real window
  - Spec: Look and layout · ADR 0002
  - Built and measured; figures are in ADR 0002. Run `nix run`, and compare with `docs/prototypes/blocks.html`.
  - Remaining: the user agrees the text and motion look right.
  - Done when: `nix run` opens a Wayland window whose block bounds and colours match the prototype at 1440×900, checked by measuring a capture; zooming in and out holds 60 fps at 1920×1080; and the user agrees the text and motion look right. Otherwise ADR 0002 is revised.

- [ ] DT-002 — Measure the ways to scan on the real disk
  - Spec: Scanning, Open questions · ADR 0001
  - A throwaway read-only program compares an ordinary folder walk, a walk in inode order, reading all btrfs metadata, and reading only what changed. Include disktree 1.5.0 as the baseline.
  - Cold runs need the file cache dropped, which slows the machine for a while: ask the user first.
  - Done when: cold and warm times on `nix-desktop` are recorded in the spec with a target figure; totals are compared with btrfs's own; and the refresh method is chosen, including how deletions are noticed.

- [ ] DT-003 — Scan the real disk and show it
  - Spec: Scanning, Packaging · Depends on: DT-001, DT-002
  - Includes the scanner, the NixOS module and the limited fallback.
  - Done when: the size and total acceptance checks pass on `nix-desktop`; links, shared extents, compressed files and unreadable folders have fixture tests; closing the window leaves no process; and without the module the app reports what it can't see.

- [ ] DT-004 — Open instantly from the saved scan
  - Spec: Scanning · Depends on: DT-003
  - Done when: a second launch shows the map within one second; an interrupted refresh keeps the old scan; a damaged saved scan is reported and replaced by a fresh one; and a refresh keeps the user's place and selection.

## M2 — Useful to browse

- [ ] DT-005 — Largest tab, details, hover and full keyboard control
  - Spec: Look and layout · Depends on: DT-003
  - The panel's space is already reserved, beside the map or under it below 1000 px. Still missing from DT-001's shell: reduced motion (eframe doesn't report the desktop's setting), a path bar that copes with paths wider than the map, and header text that doesn't overlap below about 640 px.
  - Done when: every map action works from the keyboard with visible focus, and selecting a list row reveals it on the map.

- [ ] DT-006 — Changed tab
  - Spec: Changed · Depends on: DT-004
  - Done when: fixtures with added, grown, shrunk and deleted items list the right amounts; opening twice in a day keeps the older comparison; and scans past 30 days are removed.

- [ ] DT-007 — Kinds and the Reclaim tab
  - Spec: Look and layout, Reclaim · Depends on: DT-005
  - Done when: a `target` folder with no project marker is not offered; each entry states its cost; and Docker is shown but not counted.

- [ ] DT-008 — Nix tab
  - Spec: Nix · Depends on: DT-005
  - Done when: a fixture where two old generations share a package proves the slider counts the set correctly, and protected generations can't be chosen.

## M3 — Safe cleanup

- [ ] DT-009 — Write the deletion safety tests for the user to review
  - Spec: Cleanup · Depends on: DT-007
  - Done when: each refusal, changed-item, failure and hold-to-confirm rule has a failing test named in plain language, run only against temporary folders, and the user has approved the list.

- [ ] DT-010 — Cleanup list, review screen, trash, undo and empty trash
  - Spec: Cleanup · Depends on: DT-009
  - Done when: DT-009's file tests pass and other file managers can restore what was trashed.

- [ ] DT-011 — Remove old generations
  - Spec: Nix, Cleanup · Depends on: DT-008, DT-010
  - Done when: tests cover the exact commands without running them, cancelling the password prompt changes nothing, and one real cleanup, run with the user's approval, frees the promised amount to within 2%.

- [ ] DT-012 — Review everything that can delete or has extra access
  - Range: the commit before DT-009..the commit completing DT-011, plus the scanner from DT-003
  - Check that no path skips the review screen, that no reviewed item can be swapped before it is moved, and that the scanner can't be made to write, run a program or read file contents.

## M4 — Replace the old app (outline)

Goal: this is the only disktree on both machines. Spec: Packaging, Look and layout, Acceptance. Outcomes: live Hermes theme colours, icon and desktop entry, swap in Hermes on `nix-desktop`, then `nix-laptop` after asking the user as Hermes requires.
