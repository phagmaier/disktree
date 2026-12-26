import json
import os
import subprocess
import sys

root = sys.argv[1]
SIZED = [
    ".",
    "plain",
    "packed",
    "packed/text",
    "linked",
    "linked/one",
    "linked/two",
    "shared",
    "shared/first",
    "small",
    "small/inline",
    "small/reserved",
    "store",
    "a folder/ünï/a file",
    "nested",
    "many",
]


def size_on_disk(path):
    report = subprocess.run(
        ["compsize", "-b", os.path.join(root, path)],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    total = next(line for line in report.splitlines() if line.startswith("TOTAL"))
    return int(total.split()[2])


paths = sum(len(folders) + len(files) for _, folders, files in os.walk(root))

json.dump(
    {"sizes": {path: size_on_disk(path) for path in SIZED}, "paths": paths},
    sys.stdout,
    ensure_ascii=False,
    indent=1,
)
