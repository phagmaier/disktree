# Rust with egui

Accepted 2026-12-26 under the user's delegation of technical choices. Confirmed or replaced by the result of DT-001.

One Rust codebase covers the scanner and the interface, so scan results need no translation into a scripting layer. The map is a custom drawing with several hundred rectangles, labels and animated positions, which suits egui's direct painting. eframe supports Wayland, GPU rendering and AccessKit by default.

**Alternatives.** GPUI, which disktree 1.5.0 uses, is the closest rival, but is a larger dependency shaped around the Zed editor. iced has a canvas, but its latest release is a year old. A web view would reuse the prototype but add a browser engine to an app meant to open instantly. Quickshell QML would match the desktop, but tie the app to the shell.

**Risk.** egui's text and default widgets don't look like the prototype unaided. DT-001 checks Archivo's weights, label sharpness and animation against it before anything else is built on top. If they fall short, GPUI is next.
