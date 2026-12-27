# Rust with egui

Accepted 2026-12-26 under the user's delegation of technical choices. Confirmed the same day by DT-001: the measurements below held and the user approved the text and motion.

One Rust codebase covers the scanner and the interface, so scan results need no translation into a scripting layer. The map is a custom drawing with several hundred rectangles, labels and animated positions, which suits egui's direct painting. eframe supports Wayland, GPU rendering and AccessKit by default.

**Alternatives.** GPUI, which disktree 1.5.0 uses, is the closest rival, but is a larger dependency shaped around the Zed editor. iced has a canvas, but its latest release is a year old. A web view would reuse the prototype but add a browser engine to an app meant to open instantly. Quickshell QML would match the desktop, but tie the app to the shell.

**Risk.** egui's text and default widgets don't look like the prototype unaided. DT-001 checked Archivo's weights, label sharpness and animation against it before anything else was built on top.

**Measured in DT-001 (2026-12-26, egui 0.38.1, OpenGL renderer).** Against captures of the prototype in Chromium at 1440×900:

- Block edges are within 1 px and fills are identical, in the home and whole-disk views.
- Archivo's weights come from the variable font. Text sits within 1 px, and its ink is within 10% of the prototype's using a glyph coverage gamma of 0.85. egui's dark default is about 20% too heavy at small sizes.
- Zooming in fullscreen at 1920×1080 on `nix-desktop` ran at 59.9 fps over 40 zooms. Repeat with `cargo run --release --example zoom_frames` in the development shell.

**Real data (DT-005, 2026-12-26).** Laying out text is the main cost of a frame, so names outside the map are skipped and a moving frame spends at most 3 ms on names that weren't showing yet. Labels must not get their own clip area, because each one becomes a separate draw call. With `nix-desktop`'s own scan, 40 zooms at 1920×1080 then ran at 59.9 fps with 10 of 998 frames over 20 ms (worst 34 ms), down from 28 of 962 (worst 67 ms). Most of the rest are the first frame of a zoom, when names already showing are shortened again.

egui can't switch on OpenType features, but Archivo's default digits already share a width.
