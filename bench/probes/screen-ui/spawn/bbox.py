#!/usr/bin/env python3
"""Where two PNG screencaps differ: bounding box and largest channel difference, as JSON.

Reads both into memory and writes no image, so it may look at a phone's frames.
usage: bbox.py A.png B.png
"""
import json, struct, sys, zlib


def rows(path):
    with open(path, "rb") as f:
        d = f.read()
    i, idat = 8, b""
    while i < len(d):
        n = struct.unpack(">I", d[i:i + 4])[0]
        kind = d[i + 4:i + 8]
        if kind == b"IHDR":
            w, h, depth, color = struct.unpack(">IIBB", d[i + 8:i + 18])
            assert depth == 8 and color in (2, 6), "8-bit RGB or RGBA only"
        if kind == b"IDAT":
            idat += d[i + 8:i + 8 + n]
        i += 12 + n
    raw, bpp = zlib.decompress(idat), 4 if color == 6 else 3
    stride = w * bpp
    prev, out, j = bytearray(stride), [], 0
    for _ in range(h):
        filt, line = raw[j], bytearray(raw[j + 1:j + 1 + stride])
        j += 1 + stride
        for x in range(stride if filt else 0):
            a = line[x - bpp] if x >= bpp else 0
            b = prev[x]
            c = prev[x - bpp] if x >= bpp else 0
            if filt == 1:
                p = a
            elif filt == 2:
                p = b
            elif filt == 3:
                p = (a + b) // 2
            else:
                q = a + b - c
                pa, pb, pc = abs(q - a), abs(q - b), abs(q - c)
                p = a if pa <= pb and pa <= pc else b if pb <= pc else c
            line[x] = (line[x] + p) & 255
        out.append(line)
        prev = line
    return w, h, bpp, out


w, h, bpp, a = rows(sys.argv[1])
w2, h2, bpp2, b = rows(sys.argv[2])
if (w, h) != (w2, h2):
    print(json.dumps({"sizes": [[w, h], [w2, h2]]}))
    sys.exit()
box, n, worst = None, 0, 0
for y in range(h):
    if bpp == bpp2 and a[y] == b[y]:
        continue
    for x in range(w):
        p = a[y][x * bpp:x * bpp + bpp] + (b"\xff" if bpp == 3 else b"")
        q = b[y][x * bpp2:x * bpp2 + bpp2] + (b"\xff" if bpp2 == 3 else b"")
        if p != q:
            n += 1
            worst = max(worst, *(abs(s - t) for s, t in zip(p, q)))
            box = [x, y, x, y] if box is None else [min(box[0], x), box[1], max(box[2], x), y]
print(json.dumps({"bbox_x0_y0_x1_y1": box, "diff_pixels": n, "max_channel_diff": worst}))
