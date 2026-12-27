# disktree

## Goal

A personal replacement for the `disktree` 1.5.0 package on two NixOS machines. It answers three questions at a glance: how full is the disk, what is filling it, and what can go. It should open instantly, look native to the Hermes desktop, and understand Nix.

The audience is one user on Hyprland. `nix-desktop` has a 1 TB spinning disk; `nix-laptop` has an NVMe SSD. Both use btrfs with `compress=zstd:1` and separate `/`, `/home` and `/nix` subvolumes.

"Used" and "size" mean disk space, never RAM. Terms: [GLOSSARY.md](GLOSSARY.md).

## Scope

Required: Blocks map, disk totals, saved scans, the Largest, Changed, Reclaim and Nix tabs, true sizes, guarded cleanup, Graphite theme, a flake with a NixOS module, and replacing the package in Hermes.

Excluded: background services or timers, SSH and remote scanning, network shares, deleting outside the home folder, pruning Docker, a light theme, and publishing to nixpkgs.

## Behavior

### Look and layout

[prototypes/blocks.html](prototypes/blocks.html) is the accepted reference for layout, colours, type, density, motion and wording. The user chose it on 2026-12-26 over ring and column layouts. Its data is invented, and where it differs from this spec, the spec wins.

- **Header:** free space as the largest text, used and total, a to-scale capacity bar split by kind, a legend with totals, scan status, and the cleanup button.
- **Map:** nested rectangles, area proportional to size on disk, up to four levels deep. Clicking a folder zooms in (420 ms ease-out); Backspace, Escape or the path bar goes up. With Hyprland's `animations:enabled` off, the switch the Hermes shell also follows, it changes at once. The app reads it at launch and whenever its window regains focus.
- **Folder chains** with a single folder inside, such as `.local/share`, show as one block.
- **Items too small to draw** still count toward their folder. Hovering or selecting a folder drawn with its contents says how many are missing and their total.
- **Largest** lists the 14 biggest files in the open folder. Choosing one selects its block, opening the folder it is in when that block is too small to notice. If it is still too small to draw, the details say so.
- **Colour means kind:** Nix `#5b8fe6`, apps and games `#d08a2a`, projects `#1f8f63`, media `#c45fa8`, system `#85838a`, mixed folders `#3a3a3f`. Known folders in the home folder have a fixed kind. Any other visible folder that holds `.git` or a project marker counts as projects, and the rest as apps. Diagonal stripes mean reclaimable. Red is only for the selection, the current tab and destructive or primary actions.
- **Other tokens** (surfaces, text, Archivo, square corners, no shadows) follow the Hermes design spec, `~/Hermes/docs/SPEC.md`, Design tokens. Colours come from the published Hermes theme when it is present, with these values built in as the fallback.
- **Tabs:** Changed and Reclaim move to the whole disk and grey out unrelated blocks. Nix opens the store and greys out every package the slider's choice keeps.
- **Store packages** are named without their hash. The details show the full path.
- **Narrow windows:** below 1000 px wide, the side panel moves under the map.
- **Keyboard:** arrows move between siblings, Enter opens, Backspace goes up and selects the folder just left, Space adds or removes the selection from the cleanup list. Focus is always visible.

### Scanning

- Nothing runs unless the window is open. Closing it stops the scanner too.
- On launch the last saved scan appears immediately, labelled with its date ("From 19 Dec, refreshing 40%"), while a refresh runs. Free and used space are always current. New results replace it without moving the user's place or selection. If the open folder no longer exists, the view moves to its nearest surviving parent.
- The first launch has no saved scan, so the map fills in as folders are measured. Items whose parent folder hasn't been read yet are left out until it has.
- A scan covers the root btrfs filesystem across its mounted subvolumes, plus `/boot`. Pseudo filesystems, network mounts and removable disks are skipped.
- Each file's size is what it occupies on disk after compression. Hard links and shared extents count once, for the first name found; names in the Nix store's `.links` folder give way to the package that uses the file, and a file linked into several packages belongs to the one that stays longest. The detail panel also gives the listed size when it differs.
- Space that btrfs reports as used but no file accounts for (metadata, deleted files still held open) shows as "Other" instead of being hidden.
- Full access comes from a separate read-only scanner; see [ADR 0001](adr/0001-on-demand-scanner.md). If the scanner isn't installed or fails, the app scans what the user can read, says so, and shows an "Unreadable" amount. Compressed sizes are then unavailable, and the app says that too. The amount is the file data btrfs reports minus what could be read, so it is a minimum: readable files are measured before compression. When they already add up to more than that data, as on `nix-desktop`, the number of unreadable folders is shown instead.
- Every refresh reads all of btrfs's metadata straight from the disk; see [ADR 0003](adr/0003-read-metadata-directly.md). Whatever is missing from the new scan was deleted. Changes from the last 30 seconds or so may not appear yet.
- An interrupted scan never replaces the saved one. A completed limited scan does, and keeps its limits with it.
- A saved scan that is damaged, unreadable or from another version of the app is reported and replaced by the next completed scan. A scan that can't be saved is reported too.
- Saved scans hold file names from the whole disk, so they are readable only by the user. They live in `~/.local/state/disktree`, outside the caches that Reclaim offers to remove.

### Changed

- Compares the finished scan with the last kept scan that is at least 24 hours old, and names that date. Opening the app twice in a row therefore doesn't blank the tab. While a refresh runs, the tab says it is waiting for it.
- Limited scans are only compared with limited scans, and full scans with full ones, because limited sizes are before compression.
- Lists items that appeared, grew, shrank or were deleted, largest change first. A folder that is entirely new or gone is one item. The 50 largest are listed; the rest are counted with their total.
- Blocks stay coloured when they hold, or are inside, a listed change. Choosing a deleted item selects the nearest folder that still exists.
- Hovering a block that changed by at least 50 MB says by how much, on every tab.
- A renamed or moved item shows as deleted and new.
- Changes between two openings are only visible as their total; there is no day-by-day history.

### Reclaim

Groups things that can go without losing the user's own work. Every entry says what removing it costs, and so do the details and the hover text of its block. In narrow windows the details leave it out to keep room for the list. Each group lists its 12 largest entries and counts the rest with their total.

- **Build folders:** recognised by their project marker, such as `target` beside `Cargo.toml` or `node_modules` beside `package.json`. The name alone is not enough. Hidden folders directly in the home folder are skipped, because the `node_modules` of an installed app can't be rebuilt.
- **Caches:** a fixed list of known locations, such as `~/.cache/*`, the Cargo registry and Steam's shader cache.
- **Old Nix packages:** everything that keeping only the generations that can't be removed would free. Links to the Nix tab.
- **Trash:** its current size.
- **Docker:** its folder size, shown for information. It isn't striped or counted in the reclaimable total, because the app can't tell which images are in use.

### Nix

- Splits the store into: used by the running system, held only by older system generations, held by other roots such as dev shells and user profiles, and not used by anything.
- A package held in more than one way counts for the first of these. Programs that are open hold their packages like any other root.
- What holds each package comes from Nix's own records, read while the scan runs; see [ADR 0004](adr/0004-read-nix-records-directly.md). Until the scan finishes, the tab says it is waiting. If the records can't be read, it says why.
- Lists system generations with date and the space each holds alone. The running and booted ones say so instead.
- The "keep the newest N" slider starts at 5 and shows the space freed by that exact choice, including what nothing uses, which is also given separately. It must be computed for the whole set: two removed generations can share packages that neither holds alone, so adding up the rows understates it.
- The running, booted and newest generations, and the one before the newest, can't be removed. N is never below 2.
- Removing generations also collects everything the store no longer uses, so the review screen counts and names both, with the 12 largest packages by path. Packages added since the scan are counted too; up to 12 more are named as not measured, and the total then says "at least".
- The slider's choice joins the cleanup list as one entry and follows the slider. When it removes no generation, what nothing uses can still be collected.
- The review reads Nix's records again before the button works and after every other action on the screen. The action reads them once more, even when only collecting unused packages. Nothing is removed if a reviewed generation disappeared, points to a different system, became protected or now falls within the newest N. If the running, booted or current system can't be identified, no generation can be removed.

### Cleanup

Accidental deletion should be close to impossible.

1. The map and tabs only add to or remove from the cleanup list.
2. Deletion happens only on the review screen, which lists full paths, sizes and consequences.
3. Each action needs its button held for 1.5 seconds, by pointer or by Space. Enter does nothing. Releasing early, leaving the button or losing focus cancels.
4. Files move to the freedesktop trash in the user's home, with Undo until the app closes or the trash is emptied. The screen says that space is freed only when the trash is emptied.
5. Emptying the trash and removing generations are separate actions, each marked as permanent. Every trash item is listed. Only items reviewed here or moved to the trash from this screen are emptied. Reopen the review to include changes made elsewhere.
6. Items are checked when the review screen opens and again when a scan finishes while it is open, and nothing can be removed before that check and the running scan finish. An item that can't be removed stays listed with the reason and is left out of the action.
7. After an action, the map and totals show the result without a new scan. Emptying the trash and removing generations say how much more space is free, measured on the disk. An item with a folder of another account's that can't be emptied is left whole. If removal still stops partway, the screen says so and stops offering to undo that item, whose old size stays in the map and totals until the next scan.

The map draws listed blocks hollow. The details say why something can't be listed, except in narrow windows, where only the button is missing. A block that joins a build folder or cache with folders inside it, such as `target/debug`, stands for the whole build folder or cache, and the review screen shows that path. The header button opens the review screen when something is listed, in the trash or can be undone.

Rules that apply whatever the interface does:

- Only items inside the user's home on the home subvolume can be trashed. Home itself, `.config`, `.local`, `.local/share`, `.ssh`, `.gnupg` and the trash folder are refused, as is everything inside `.ssh`, `.gnupg` and the trash folder, and any folder containing a mount point or nested subvolume.
- Cleanup is unavailable if the home folder doesn't match the local account. Symlinks are never followed, even on the way to the home folder. The link itself is the item.
- Just before acting, each item is checked against what was reviewed (same file identity, type and modification time). Anything different is skipped and named; the rest continues. An edit deeper inside a reviewed folder doesn't change the folder itself, so it goes unnoticed; Undo brings it back.
- A failed move leaves the original in place and names the reason. There is no fallback to permanent deletion.
- While an action runs, every way of editing the list or starting another action is disabled.
- Store paths are only ever removed by Nix's own commands.
- Removing generations always asks for the password through polkit; see [ADR 0005](adr/0005-remove-generations-with-run0.md). It must not use `sudo`, which is passwordless on these machines and would skip the prompt. Cancelling the prompt changes nothing. Collecting only what nothing uses needs no password.
- Deletion never goes through the privileged scanner.

### Packaging

- A flake provides the package, a NixOS module (`programs.disktree.enable`) and a development shell. The module installs the app and grants the scanner its access.
- The command and desktop entry stay `disktree`, so existing launchers keep working. The module and the nixpkgs package aren't installed together.
- Hermes takes it as a flake input, like the user's other apps, and drops `disktree` from `home/phagmaier/apps.nix`.

## Decisions

Chosen by the user: Blocks, the five features, no background process, pre-approved scanner access, and the cleanup flow.

Delegated to the agent:

- Rust throughout, with egui for the interface: [ADR 0002](adr/0002-rust-and-egui.md).
- Read metadata directly and in full on every refresh: [ADR 0003](adr/0003-read-metadata-directly.md).
- Keep the name `disktree`. No code is taken from the existing project.
- Keep a saved scan per day for 30 days, separately for full and limited scans, so Changed always has a comparison and storage stays bounded. After a longer break, the last scan before it stays until a newer one is a day old.

## Acceptance

- Launching with a saved scan shows the full map within one second on `nix-desktop` with a warm file cache.
- A completed scan's total matches the used space btrfs reports to within 1%, counting "Other".
- For a sample of compressed files and folders, sizes match `compsize`.
- Zooming holds 60 frames per second at 1920×1080 on `nix-desktop` (Intel UHD 630).
- A refresh on `nix-desktop` finishes within 35 seconds, cold or warm. It takes 28 seconds for 2.36 million inodes, or 34.6 when Nix's records aren't in the file cache, such as after a restart; disktree 1.5.0 had counted only 80,600 files when stopped after 75 seconds cold.
- After the window closes, no disktree process remains.
- Clicking, pressing Enter or holding for under 1.5 seconds deletes nothing. Every refusal rule has a test that tries it.
- The size of the files a generation cleanup removes matches the slider's figure to within 2%. Free space can rise slightly less: in the cleanup on 2026-12-26, 10.50 GB of files gave 10.25 GB, which the user accepted.
- With the module removed, the app still runs with its limited scan and says what is missing.

## Open questions

None.
