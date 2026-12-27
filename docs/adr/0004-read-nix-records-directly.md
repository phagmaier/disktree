# Read Nix's records directly

Accepted 2026-12-26 under the user's delegation of technical choices.

The Nix tab needs to know which packages each root keeps. The app reads the references from Nix's SQLite database, `/nix/var/nix/db/db.sqlite`, which every user may read, and works out the rest in memory. It asks Nix's own commands for the two things that aren't in the database: the roots (`nix-store --gc --print-roots`) and the `keep-derivations` and `keep-outputs` settings.

**Alternatives.** `nix-store --gc --print-dead` answers only for the roots that exist now, not for a set of generations that might be removed. `nix path-info --all` leaves out which recipe made each output, which decides what those two settings keep. Finding the roots without Nix would miss programs run by other users.

**Checked on `nix-desktop` (2026-12-26).** Every package the app marks as unused was among the 2,817 that `--print-dead` listed; the 56 it doesn't mark take no space. A separate calculation of their size from the raw scan came within 0.8%.

**Speed.** The database is in 13,519 pieces on the spinning disk, and reading it in file order takes 24 seconds when it isn't cached. The app finds the pages of the three tables it needs, 26 of 68 MB, and asks the kernel to load them in disk order, which takes about 4 seconds. This happens during the scan and slows it by 6 to 7 seconds. Finding the pages is only a hint: SQLite still reads the data, so a mistake there costs time, not correctness.

**Consequences.**

- The app depends on the layout of three tables in Nix's database. If it changes, the Nix tab says the records couldn't be read and the rest still works.
- Listing the roots makes Nix drop links to build results that no longer exist, as any collection does.
- Data that packages share through copied extents counts for the first package found, not the one that stays longest. That was 40 MB of 31 GB.
