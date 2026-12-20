#!/usr/bin/env python3
"""Checksum helper for the release workflow (same on Linux, macOS and Windows runners).

  release-sums.py write FILE...              print `<sha256>  <name>` lines, LF only, to stdout
  release-sums.py check SUMS COUNT [GLOB...] verify SUMS in the current directory; with GLOBs, the
                                             files they match must be exactly the listed ones, and
                                             there must be exactly COUNT of them

`check` exits 1 and prints every problem. It never passes on an empty or partly verified file.
"""
import fnmatch
import hashlib
import os
import re
import sys

LINE = re.compile(rb"^([0-9a-f]{64})  ([^ /\\]+)$")


def sha(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def write_lines(files):
    return b"".join(f"{sha(f)}  {os.path.basename(f)}\n".encode() for f in files)


def check(sums_path, globs, count):
    problems = []
    listed = {}
    data = open(sums_path, "rb").read()
    for n, raw in enumerate(data.split(b"\n")[:-1] if data.endswith(b"\n") else data.split(b"\n"), 1):
        m = LINE.match(raw)
        if not m:
            problems.append(f"{sums_path}:{n}: not a `<sha256>  <name>` line with LF ending: {raw!r}")
            continue
        name = os.fsdecode(m.group(2))
        if name in listed:
            problems.append(f"{sums_path}:{n}: duplicate entry for {name!r}")
            continue
        listed[name] = m.group(1).decode()
    for name, want in listed.items():
        if not os.path.isfile(name):
            problems.append(f"{name!r}: listed but missing")
        elif sha(name) != want:
            problems.append(f"{name!r}: sha256 mismatch")
    if len(listed) != count:
        problems.append(f"{len(listed)} entries listed, expected {count}")
    if globs:
        present = {f for f in os.listdir(".") if any(fnmatch.fnmatch(f, g) for g in globs)}
        for f in sorted(present - set(listed)):
            problems.append(f"{f!r}: archive not covered by {sums_path}")
        if len(present) != count:
            problems.append(f"{len(present)} archives present, expected {count}")
    return problems


def main(argv):
    if len(argv) >= 3 and argv[1] == "write":
        sys.stdout.buffer.write(write_lines(argv[2:]))
        return 0
    if len(argv) >= 4 and argv[1] == "check":
        problems = check(argv[2], argv[4:], int(argv[3]))
        for p in problems:
            print("FAIL:", p, file=sys.stderr)
        if not problems:
            print(f"ok: {argv[3]} archives verified")
        return 1 if problems else 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
