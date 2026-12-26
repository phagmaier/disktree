# Read btrfs metadata straight from the disk, all of it, every time

Accepted 2026-12-26 from DT-002's measurements, under the user's delegation of technical choices.

The scanner opens the btrfs block device read-only and walks the file system's own trees, instead of asking the kernel about each file or searching the trees through `ioctl`. Every refresh reads all of them.

**Why.** On a spinning disk the time goes to seeking. Knowing every block's address in advance lets the scanner read each tree level in disk order, joining neighbours into larger reads. Nothing that goes through the kernel's file or search calls can do that.

Measured on `nix-desktop` (2.36 million inodes, 2.89 million names, 143,800 metadata leaves):

| Method | Cold | Warm |
| --- | --- | --- |
| Direct read, in disk order | 25 s | 25 s |
| Kernel tree search, 6 threads | over 200 s | 0.9 s |
| Kernel tree search, 1 thread | 234 s, cache partly filled | 2.2 s |
| Folder walk in inode order, 6 threads | over 240 s | 2.3 s |
| Ordinary folder walk, 6 threads | 336 s | 2.7 s |
| disktree 1.5.0, `-X /` | over 75 s, with 80,600 files counted | over 60 s, with 2.0 million counted |

"Over" means the run was stopped there. disktree's run also covers other mounted file systems, because without `-X` it skips `/home` and `/nix`; its warm run still made 3,100 disk reads. Direct reads bypass the file cache, so cold and warm are the same. Thread count (1 or 4) and the gap joined into one read (64 KiB to 1 MiB) made under 3 s of difference; 4 threads and 256 KiB were fastest.

Added up once per extent, sizes came to 117,241,876,480 bytes against 117,241,511,936 that btrfs reported for data minutes earlier. A folder walk gives 172 GB, because file calls report sizes before compression.

**Deletions.** Each refresh builds a complete new tree, so anything missing from it is gone. Reading only blocks written since the last scan also works, and notices deletions because the block that held the entry is rewritten. It took 3 s for the last hour's changes, 13 s for a day's, 16 s for three days' and 25 s for a week's. That gain isn't worth keeping every block's contents on disk between launches while the saved scan already fills the window. Revisit if the refresh feels slow.

**Constraints.**

- Reads use `O_DIRECT`, because the kernel's cached copy of the device can be out of date.
- Blocks can be reused while the scan runs; one run in seven met one. Each block's checksum, address and generation must match its parent's record. On a mismatch, start again from the current superblock, keeping blocks already read whose address and generation still match.
- Disk order leaves the first scan's map almost empty until the end, because everything under a folder waits for that folder's own block: 0.5% of used space had a place after 18 s. Reading up to 320 blocks of the topmost folders first fills it steadily (22% at 12 s, 58% at 20 s) without lengthening the scan.
- The scan sees the last committed state, normally up to 30 seconds old.
- Only one device with `single` or `DUP` metadata is supported, with `/` mounted from the top of the file system. Both machines qualify. Anything else uses the limited scan and says so.
- Small files stored inside metadata (634 MB here) are already part of btrfs's metadata figure, so "Other" must not count them twice.
- The scanner parses raw blocks, so bounds are checked on every field, and damaged input gives an error rather than a crash.

**Alternative.** Kernel tree search is far quicker once the cache is warm, but that is not the state at first launch, and it needs `CAP_SYS_ADMIN`.
