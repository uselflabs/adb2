"""mkjar.py DIR OUT.jar: the UI helper jar from DIR/classes.dex.

The entry is stored with a fixed timestamp, and its data starts on a 4-byte boundary of the file,
which ART needs to map the dex in place (checked after writing). Run by build.sh.
"""
import struct
import sys
import zipfile

NAME = "classes.dex"
ALIGN = 4

tmp, out = sys.argv[1:3]
with zipfile.ZipFile(out, "w") as z:
    zi = zipfile.ZipInfo(NAME, date_time=(1980, 1, 1, 0, 0, 0))
    zi.compress_type = zipfile.ZIP_STORED
    zi.external_attr = 0o644 << 16
    zi.create_system = 3
    # zipalign's padding block (id 0xd935): u16 id, u16 size, u16 alignment, zeros
    pad = -(30 + len(NAME) + 6) % ALIGN
    zi.extra = struct.pack("<HHH", 0xD935, 2 + pad, ALIGN) + bytes(pad)
    with open(f"{tmp}/{NAME}", "rb") as f:
        z.writestr(zi, f.read())
    zi.extra = b""  # the padding belongs to the local header only, not the central directory

with zipfile.ZipFile(out) as z, open(out, "rb") as f:
    f.seek(z.getinfo(NAME).header_offset + 26)
    n, e = struct.unpack("<HH", f.read(4))
    at = 30 + n + e
    if at % ALIGN:
        sys.exit(f"{NAME}: data at {at}, not {ALIGN}-aligned")
