"""mkjar.py DIR OUT.jar: the UI helper jar from DIR/classes.dex and DIR/lib/<abi>/libadb2shot.so.

Every entry is stored with a fixed timestamp; each library's data starts on a 16 KB boundary of the
file (checked after writing). Run by build.sh.
"""
import struct
import sys
import zipfile

ALIGN = 16384
NAMES = ["classes.dex", "lib/arm64-v8a/libadb2shot.so", "lib/x86_64/libadb2shot.so"]

tmp, out = sys.argv[1:3]
with zipfile.ZipFile(out, "w") as z:
    for name in NAMES:
        zi = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
        zi.compress_type = zipfile.ZIP_STORED
        zi.external_attr = 0o644 << 16
        zi.create_system = 3
        if name.endswith(".so"):
            # zipalign's padding block (id 0xd935): u16 id, u16 size, u16 alignment, zeros
            pad = -(z.fp.tell() + 30 + len(name) + 6) % ALIGN
            zi.extra = struct.pack("<HHH", 0xD935, 2 + pad, ALIGN) + bytes(pad)
        with open(f"{tmp}/{name}", "rb") as f:
            z.writestr(zi, f.read())
        zi.extra = b""  # the padding belongs to the local header only, not the central directory

with zipfile.ZipFile(out) as z, open(out, "rb") as f:
    for zi in z.infolist():
        f.seek(zi.header_offset + 26)
        n, e = struct.unpack("<HH", f.read(4))
        at = zi.header_offset + 30 + n + e
        if zi.filename.endswith(".so") and at % ALIGN:
            sys.exit(f"{zi.filename}: data at {at}, not {ALIGN}-aligned")
