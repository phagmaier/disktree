# Terms

## Size on disk

Space a file occupies after compression, counting shared data once. The default meaning of "size" in the app.

## Listed size

The length a file reports, as `ls` shows it. Usually larger than its size on disk here, because btrfs compresses.

## Saved scan

The result of a completed scan, stored in a file. Unrelated to btrfs snapshots, which the app doesn't use.

## Reclaimable

Can be removed without losing the user's own work, because it can be rebuilt or downloaded again, or was already deleted. It may still cost time.

## Cleanup list

Items the user has chosen to remove. Being on it changes nothing on disk.

## Generation

A NixOS system generation, one per rebuild. User profile generations count as other roots.
