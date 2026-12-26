# Privileged scanner that runs only with the app

Accepted 2026-12-26.

A small read-only program does the scanning with extra access. The app starts it and it exits with the app. The user approves it once by enabling the NixOS module.

**Why it needs access.** The user's account can't read parts of the disk, including Docker's folder. The btrfs calls that list metadata directly and give compressed sizes need `CAP_SYS_ADMIN`. The desktop's spinning disk makes this matter: an unprivileged `dust` scan of the home folder hadn't finished after 50 seconds at 26% CPU, so time goes to seeking rather than computing.

**Alternatives.** A background service would give instant results and daily history, but the user wants nothing running while the app is closed. A password prompt per scan adds friction to every launch. No extra access leaves blind spots and no compressed sizes; it remains the fallback.

**Constraints.**

- `security.wrappers` grants the capabilities, executable only by `wheel`.
- `CAP_SYS_ADMIN` is close to root, so the scanner stays small: no network, no writing, no running other programs, no environment-controlled behaviour, and no caller-supplied paths. It drops its access as soon as it has opened what it needs, where the calls allow it.
- It parses nothing from the app beyond a fixed set of options.

**Consequence.** Any program running as the user can start the scanner and read file names and sizes across the disk. On these machines that adds little, because `wheel` already has passwordless `sudo`.
