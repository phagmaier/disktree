import gzip
import struct
import sys

SECTOR = 4096
NODE = 16384
SUPERBLOCK = 64 << 10

image, packed = sys.argv[1:]
with open(image, "rb") as disk:
    content = disk.read()
file_system = content[SUPERBLOCK + 32 : SUPERBLOCK + 48]
with gzip.GzipFile(packed, "wb", compresslevel=9, mtime=0) as out:
    position = 0
    while position + NODE <= len(content):
        if content[position + 32 : position + 48] == file_system:
            out.write(struct.pack("<Q", position))
            out.write(content[position : position + NODE])
            position += NODE
        else:
            position += SECTOR
