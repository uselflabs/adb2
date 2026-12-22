#!/usr/bin/env python3
"""Does an .idsig belong to this APK? From the dropped incremental install (#69), stdlib only.

Usage: idsig_check.py APK IDSIG    exit 0 = match, 1 = no match, 2 = unreadable or unsupported

Recomputes the fs-verity style Merkle root over the APK (SHA-256, 4 KiB blocks, zero-padded last
block) and compares it with raw_root_hash in the v4 signature. A salted signature is unsupported:
fs-verity pads the salt and apksigner writes none. It does not check who signed: the device does that.
"""
import hashlib, os, struct, sys

BLOCK = 4096


def field(b, at):
    n = struct.unpack_from("<i", b, at)[0]
    if n < 0 or at + 4 + n > len(b):
        raise ValueError("truncated field")
    return b[at + 4:at + 4 + n], at + 4 + n


def level(blocks):
    return b"".join(hashlib.sha256(b.ljust(BLOCK, b"\0")).digest() for b in blocks)


def main(apk, idsig):
    b = open(idsig, "rb").read()
    version = struct.unpack_from("<i", b)[0]
    info, _ = field(b, 4)
    algo, log2 = struct.unpack_from("<iB", info)
    salt, at = field(info, 5)
    want, _ = field(info, at)
    if (version, algo, log2, len(salt), len(want)) != (2, 1, 12, 0, 32) or not os.path.getsize(apk):
        raise ValueError(f"unsupported version={version} algo={algo} log2={log2} salt={len(salt)} root={len(want)}")
    with open(apk, "rb") as f:
        h = level(iter(lambda: f.read(BLOCK), b""))
    while len(h) > 32:
        h = level(h[i:i + BLOCK] for i in range(0, len(h), BLOCK))
    print("match" if h == want else "NO MATCH", h.hex()[:16], want.hex()[:16])
    return 0 if h == want else 1


try:
    sys.exit(main(*sys.argv[1:3]))
except (OSError, ValueError, struct.error, TypeError) as e:
    print(f"idsig_check: {e}", file=sys.stderr)
    sys.exit(2)
