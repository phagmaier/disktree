#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d /tmp/disktree-image.XXXXXX)
disk=$work/mounted
image=$work/disk.img

cleanup() {
  cd /
  exec 9>&-
  if mountpoint -q "$disk"; then sudo umount "$disk"; fi
  rm -r --one-file-system "$work"
}
trap cleanup EXIT

attach() {
  sudo mount -o loop,nossd,compress=zstd:1,noatime,commit=300 "$image" "$disk"
}

capture() {
  sudo btrfs filesystem sync "$disk"
  sudo cp --sparse=always "$image" "$work/$1.img"
  sudo chown "$(id -u)" "$work/$1.img"
  sudo python3 "$here/expect.py" "$disk" >"$here/$1.json"
  python3 "$here/pack.py" "$work/$1.img" "$here/$1.blocks.gz"
}

mkdir "$disk"
truncate -s 256M "$image"
mkfs.btrfs --quiet --metadata dup --data single "$image"
attach
sudo chown "$(id -u)" "$disk"
cd "$disk"

mkdir -p plain packed linked/one linked/two shared small store/.links "a folder/ünï"
head -c 1M /dev/urandom >plain/random
yes 'the same line again' | head -c 3M >packed/text || true
head -c 300K /dev/urandom >linked/one/original
ln linked/one/original linked/two/again
head -c 700K /dev/urandom >shared/first
cp --reflink=always shared/first shared/second
head -c 64K /dev/urandom | dd of=shared/second bs=64K seek=2 conv=notrunc status=none
printf 'tiny' >small/inline
truncate -s 40M small/hole
fallocate -l 2M small/reserved
printf 'spaces' >"a folder/ünï/a file"
head -c 200K /dev/urandom >store/.links/0abc
ln store/.links/0abc store/package
sudo btrfs --quiet subvolume create nested
sudo chown "$(id -u)" nested
mkdir nested/inside
head -c 150K /dev/urandom >nested/inside/file
mkdir many
for folder in {1..60}; do
  mkdir "many/$folder"
  for file in {1..50}; do printf '%s' "$folder $file" >"many/$folder/a rather long file name $file"; done
done
exec 9>held-open
head -c 500K /dev/urandom >&9
rm held-open
capture before

exec 9>&-
for round in {1..5}; do
  cd /
  sudo umount "$disk"
  attach
  cd "$disk"
  rm -r "many/$round"
  for folder in many/*; do printf '%s' "round $round" >"$folder/a rather long file name $round"; done
  head -c 20K /dev/urandom >"plain/round $round"
  sudo btrfs filesystem sync "$disk"
done
capture after
