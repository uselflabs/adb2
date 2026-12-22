#!/usr/bin/env python3
"""The hash tree of an .idsig, independent of adb2's Rust (#69), stdlib only.

Usage: idsig_tree.py vectors           print the literals the Rust tests use
       idsig_tree.py layout IDSIG...   do the stored pages hash into one another, root level first?

`layout` reads only the signature file, never the APK.
"""
import hashlib, struct, sys

PAGE = 4096


def digest(salt, block):
    return hashlib.sha256(salt + block.ljust(PAGE, b"\0")).digest()


def build(data, salt):
    """Root and stored tree: levels zero-padded to whole pages, the data's digests last."""
    level = b"".join(digest(salt, data[i:i + PAGE]) for i in range(0, len(data), PAGE))
    levels = []
    while len(level) > 32:
        level = level.ljust((len(level) + PAGE - 1) // PAGE * PAGE, b"\0")
        levels.append(level)
        level = b"".join(digest(salt, level[i:i + PAGE]) for i in range(0, len(level), PAGE))
    return level, b"".join(reversed(levels))


def layout(path):
    """(consistent, pages per level from the root down)."""
    b = open(path, "rb").read()
    n = struct.unpack_from("<i", b, 4)[0]
    info, at = b[8:8 + n], 8 + n
    at += 4 + struct.unpack_from("<i", b, at)[0]
    size = struct.unpack_from("<i", b, at)[0]
    tree = b[at + 4:at + 4 + size]
    n = struct.unpack_from("<i", info, 5)[0]
    salt, root = info[9:9 + n], info[13 + n:45 + n]
    pages = [tree[i:i + PAGE] for i in range(0, len(tree), PAGE)]
    if not pages:
        return False, []  # one block of data: nothing stored to check
    ok = digest(salt, pages[0]) == root
    start, levels = 0, [1]
    while start + levels[-1] < len(pages):
        above = b"".join(pages[start:start + levels[-1]])
        start += levels[-1]
        n = 0
        while start + n < len(pages) and above[32 * n:32 * n + 32] == digest(salt, pages[start + n]):
            n += 1
        ok = ok and n > 0 and not any(above[32 * n:])
        if not n:
            break
        levels.append(n)
    return ok, levels


def vectors():
    counting = lambda n: bytes(i % 251 for i in range(n))
    root, tree = build(counting(129 * PAGE), b"")
    print("129 blocks: root", root.hex(), "tree bytes", len(tree), "sha256", hashlib.sha256(tree).hexdigest())
    root, tree = build(counting(4097), b"salt")
    print("4097 bytes, salt 'salt': root", root.hex(), "digests", tree[:32].hex(), tree[32:64].hex())


if sys.argv[1:] == ["vectors"]:
    vectors()
elif sys.argv[1:2] == ["layout"] and len(sys.argv) > 2:
    results = [(p, layout(p)) for p in sys.argv[2:]]
    for path, (ok, levels) in results:
        print("consistent" if ok else "NOT CONSISTENT", levels, path.rsplit("/", 1)[-1])
    sys.exit(0 if all(ok for _, (ok, _) in results) else 1)
else:
    sys.exit(__doc__)
