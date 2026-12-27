# Terms

## Size on disk

Space a file occupies after compression, counting shared data once. The default meaning of "size" in the app.

## Listed size

The length a file reports, as `ls` shows it. Usually larger than its size on disk here, because btrfs compresses.

## Saved scan

The result of a completed scan, stored in a file. Unrelated to btrfs snapshots, which the app doesn't use.

## Reclaimable

A candidate for cleanup, not a promise that removing it is harmless or will free its full size. Some items can be rebuilt or downloaded again; others cost clipboard history, a chance to restore trashed files or the ability to roll back a generation.

## Cleanup list

Items the user has chosen to remove. Being on it changes nothing on disk.

## Generation

A NixOS system generation, one per rebuild. User profile generations count as other roots.
