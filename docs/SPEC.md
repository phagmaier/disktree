# disktree

## Goal

A personal replacement for the `disktree` 1.5.0 package on two NixOS machines. It answers three questions at a glance: how full is the disk, what is filling it, and what can go. It should open instantly, look native to the Hermes desktop, and understand Nix.

The audience is one user on Hyprland. `nix-desktop` has a 1 TB spinning disk; `nix-laptop` has an NVMe SSD. Both use btrfs with `compress=zstd:1` and separate `/`, `/home` and `/nix` subvolumes.

"Used" and "size" mean disk space, never RAM. Terms: [GLOSSARY.md](GLOSSARY.md).

## Scope

Required: Blocks map, disk totals, saved scans and manual refresh, the Largest, Changed, Reclaim and Nix tabs, search and file location actions, true sizes, guarded cleanup, Graphite theme, a flake with a NixOS module, and replacing the package in Hermes.

Excluded: background services or timers, SSH and remote scanning, network shares, deleting outside the home folder, pruning Docker, a light theme, and publishing to nixpkgs.

## Behavior

### Look and layout

[prototypes/blocks.html](prototypes/blocks.html) is the visual starting point. The user chose Blocks on 2026-12-26 over ring and column layouts. Keep its layout, typography and motion. Its data is invented; the refinements below take precedence over the prototype.

- **Header:** free space is the largest text. Use finer units near full so 400 MB reads "400 MB free", not "0 GB free". Show used space, percentage used and total capacity, a to-scale bar split by kind with a clearly distinguishable free segment, the legend with totals, scan status, Refresh and cleanup.
- **Cleanup button:** show a compact, inactive "Cleanup · 0" when there is nothing to review. With items queued, make "Review cleanup" and the queued size prominent. With only trash or Undo available, keep "Review trash" accessible.
- **Map:** nested rectangles, area proportional to size on disk, up to four levels deep. Clicking a folder zooms in (420 ms ease-out); Backspace, Escape or the path bar goes up. With Hyprland's `animations:enabled` off, the switch the Hermes shell also follows, it changes at once. The app reads it at launch and whenever its window regains focus.
- **Folder chains** with a single folder inside, such as `.local/share`, show as one block.
- **Items too small to draw** still count toward their folder. Hovering or selecting a folder drawn with its contents says how many are missing and their total.
- **Labels:** large blocks show a name and prominent size, medium blocks a name and smaller size, small blocks a useful name only. Leave tiny blocks unlabelled rather than showing fragments like "me…". Preserve meaningful file extensions when shortening names where space permits. Hover and keyboard selection still identify unlabelled blocks.
- **Colour means kind:** use slightly softer versions of the Blocks palette consistently across the map, legend, bar and lists. Base colours: Nix `#5b8fe6`, apps and games `#d08a2a`, projects `#1f8f63`, media `#c45fa8`, system `#85838a`, mixed folders `#3a3a3f`. Keep small labels legible and diagonal reclaim stripes subtle but recognisable. Known folders in the home folder have a fixed kind. Any other visible folder that holds `.git` or a project marker counts as projects, and the rest as apps. Red is only for the selection, the current tab and destructive or primary actions.
- **Selection:** pair the red map outline with a dark inner edge so it stands out on every kind. Hover outlines are light. Give selected rows a red left edge distinct from the hover background and keyboard focus. Keep proportional row bars; drop redundant separator lines.
- **Other tokens** (surfaces, text, Archivo, square corners, no shadows) follow the Hermes design spec, `~/Hermes/docs/SPEC.md`, Design tokens. Colours come from the published Hermes theme, `~/.local/state/hermes/theme/colors.toml`, with these values built in as the fallback. The app reads it at launch and whenever its window regains focus. A missing, damaged, incomplete or light theme gives the whole built-in palette, never a mixture. Kind colours stay the app's own.
- **Panel:** lead with the useful number, not a second tab title. Largest shows the open folder's size and the count and location of the files listed. Changed shows net change and the comparison date. Reclaim shows potentially reclaimable space. Nix leads with what the current choice frees; keep the store total and breakdown visible. Explain missing or pending data instead of showing a misleading zero.
- **Details:** when nothing is selected, use a one-line folder summary. It can expand to show the open folder's details and actions. Selecting an item expands its name, full path, size on disk, listed size when different, share of the current map, applicable notes and actions. Store package names omit the hash; their paths retain it.
- **Narrow windows:** below 1000 px wide, compact the header and move the panel under the map. Let the user drag the divider or adjust it with the keyboard. Keep both panes usable as the window resizes, including during a refresh or with long paths.

### Navigation and file discovery

- **Tabs:** within a window, remember each tab's open folder and selection independently. Initially Largest opens home, Changed and Reclaim show the whole disk and Nix opens the store when available. Changed and Reclaim grey out unrelated blocks. Nix greys out packages the slider's choice keeps. Returning to a tab restores its place, even after a refresh, using the nearest surviving parent for a missing path. Explicit navigation to a result takes precedence over a remembered place.
- **Legend:** choose a kind to dim other kinds without changing the map layout, totals, selection or cleanup list. Keep the active kind visible in the legend. This only narrows the current tab's highlights. Choose it again to clear it, or switch tabs to return to the new tab's normal highlighting.
- **Largest** lists the 14 biggest files in the open folder. Choosing one selects its block, opening the folder it is in when that block is too small to notice. If it is still too small to draw, the details say so.
- **Search:** Ctrl+F searches the whole displayed scan by file, folder or hash-free Nix package name. Match parts of names regardless of case. Show paths to distinguish duplicate names. Support arrows and Enter as well as clicking. Choosing a result reveals it in Largest, clearing any kind filter. Escape cancels without moving the map. Show no matches explicitly and never act on a stale result after a refresh.
- **File actions:** "Copy path" copies the full absolute path. "Open containing folder" opens its parent in the desktop file manager, never the file itself. Offer these only for real paths, not accounting entries such as Other. Report failures without losing the selection.
- **Keyboard:** on the map, arrows move between siblings, Enter opens, Backspace goes up and selects the folder just left, Space adds or removes the selection from the cleanup list. `?` shows the shortcuts, including search. Escape dismisses help or search before navigating up. Text entry never triggers map or cleanup shortcuts. Focus is always visible and returns to the previous control on dismissal.

### Scanning

- Nothing runs unless the window is open. Closing it stops the scanner too.
- On launch the last saved scan appears immediately, labelled with its date ("From 19 Dec, refreshing 40%"), while a refresh runs. Free and used space are always current. New results replace it without moving the user's place or selection. If the open folder no longer exists, the view moves to its nearest surviving parent.
- Refresh beside the scan status starts a new scan without reopening the window. Keep the displayed results usable and the cleanup list and Undo history intact. Show a thin progress line when the percentage is known; hide it on completion. Don't start another scan during a scan, review or cleanup. A review opened during a scan still waits for it and rechecks the results.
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

Label the estimate "Potentially reclaimable", not "Safe to reclaim". The panel says "Review what can be removed and what you'll lose." Every entry says what removing it costs, and so do the details and the hover text of its block. In narrow windows the details leave it out to keep room for the list. Each group lists its 12 largest entries and counts the rest with their total. Group descriptions must not promise that lost data, such as clipboard history, will be recreated.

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

Separate the estimates for space freed by each permanent action now from space that moving files to trash can free only after emptying it. Don't count refused items or count the same bytes twice. Use a neutral hold button for moving to trash and red hold buttons for permanent actions. Show progress on each. Keep the action result and available Undo in a strip below the scrolling page, so neither covers the paths, controls or keyboard focus. When an action has problems, the strip counts them and "Show why" scrolls to the reasons.

1. The map and tabs only add to or remove from the cleanup list.
2. Deletion happens only on the review screen, which lists full paths, sizes and consequences.
3. Each action needs its button held for 1.5 seconds, by pointer or by Space. Enter does nothing. Releasing early, leaving the button or losing focus cancels.
4. Files move to the freedesktop trash in the user's home, with Undo until the app closes or the trash is emptied. The screen says that space is freed only when the trash is emptied.
5. Emptying the trash and removing generations are separate actions, each marked as permanent. Every trash item is listed. Only items reviewed here or moved to the trash from this screen are emptied. Reopen the review to include changes made elsewhere.
6. Items are checked when the review screen opens and again when a scan finishes while it is open, and nothing can be removed before that check and the running scan finish. An item that can't be removed stays listed with the reason and is left out of the action. That includes trash items that can't be emptied, such as one with a folder of another account's.
7. After an action, the map and totals show the result without a new scan. Emptying the trash and removing generations say how much more space is free, measured on the disk. An item with a folder of another account's that can't be emptied is left whole. If removal still stops partway, the screen says so and stops offering to undo that item, whose old size stays in the map and totals until the next scan.

The map draws listed blocks hollow. The details say why something can't be listed, except in narrow windows, where only the button is missing. A block that joins a build folder or cache with folders inside it, such as `target/debug`, stands for the whole build folder or cache, and the review screen shows that path. The header button opens the review screen when something is listed, in the trash or can be undone.

Rules that apply whatever the interface does:

- Only items inside the user's home on the home subvolume can be trashed. Home itself, `.config`, `.local`, `.local/share`, `.ssh`, `.gnupg` and the trash folder are refused, as is everything inside `.ssh`, `.gnupg` and the trash folder, and any folder containing a mount point or nested subvolume.
- Cleanup is unavailable if the home folder doesn't match the local account. Symlinks are never followed, even on the way to the home folder. The link itself is the item.
- Just before acting, each item is checked against what was reviewed (same file identity, type and modification time). Anything different is skipped and named; the rest continues. A skipped item leaves the estimates and the action until the review is reopened or a new scan rechecks it. Its row says why. An edit deeper inside a reviewed folder doesn't change the folder itself, so it goes unnoticed; Undo brings it back.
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

Chosen by the user: Blocks with the UI refinements above, the five features, no background process, pre-approved scanner access, and the cleanup flow.

Delegated to the agent:

- Rust throughout, with egui for the interface: [ADR 0002](adr/0002-rust-and-egui.md).
- Read metadata directly and in full on every refresh: [ADR 0003](adr/0003-read-metadata-directly.md).
- Keep the name `disktree`. No code is taken from the existing project.
- Keep a saved scan per day for 30 days, separately for full and limited scans, so Changed always has a comparison and storage stays bounded. After a longer break, the last scan before it stays until a newer one is a day old.

## Acceptance

- At 1440×900 and 720×900 the native window keeps the header, map, list and actions accessible. At 720×900 with nothing selected, at least two complete Largest rows fit during a normal refresh with the default split. Resizing the split can reveal more without hiding the map.
- Selection has a visible edge with at least 3:1 contrast against each category fill. Hovering another item doesn't obscure the selection or keyboard focus.
- Opening Changed from a project and returning to Largest restores the project and selection. A search can distinguish two identically named files and reveal the chosen one; copying a Nix path includes its hash.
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

- When the selected item disappears, the selection moves to its nearest surviving parent. After trashing `tern/target`, Space or "Add to cleanup list" would therefore list all of `tern`. The review still names the full path. Should the selection clear instead?
- When generations are removed twice within five minutes, does the second removal ask for the password again, as Cleanup requires? Check at the user's next cleanup; don't remove generations just to test it.
