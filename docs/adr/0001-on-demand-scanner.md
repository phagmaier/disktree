# Privileged scanner that runs only with the app

Accepted 2026-12-26. Its access was narrowed the same day by DT-002; see [ADR 0003](0003-read-metadata-directly.md).

A small read-only program does the scanning with extra access. The app starts it and it exits with the app. The user approves it once by enabling the NixOS module.

**Why it needs access.** The user's account can't read parts of the disk, including Docker's folder. Compressed sizes are only in btrfs's metadata, which an ordinary user can't read. Speed on the desktop's spinning disk depends on reading that metadata directly: an unprivileged `dust` scan of the home folder hadn't finished after 50 seconds at 26% CPU, so time goes to seeking rather than computing.

**Alternatives.** A background service would give instant results and daily history, but the user wants nothing running while the app is closed. A password prompt per scan adds friction to every launch. No extra access leaves blind spots and no compressed sizes; it remains the fallback.

**Constraints.**

- `security.wrappers` grants `CAP_DAC_READ_SEARCH` and nothing else, executable only by `wheel`. DT-002 confirmed that this is enough to open the disk for reading as an ordinary user. It can't write.
- That still allows reading any file, so the scanner stays small: no network, no writing, no running other programs, no environment-controlled behaviour, and no caller-supplied paths. It drops the capability once the disk is open and `/boot` is listed, before any other thread starts, and reads only metadata from the disk.
- It marks itself untraceable first. Otherwise, once the capability is gone, any program run by the user could copy its open disk handle and read file contents.
- It parses nothing from the app beyond a fixed set of options.

**Consequence.** Any program running as the user can start the scanner and read file names and sizes across the disk. On these machines that adds little, because `wheel` already has passwordless `sudo`.
