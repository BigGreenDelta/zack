"""loud.py <out.png>: a wallpaper as loud as it gets, diagonal colour bands. For pictures of glass."""
import colorsys, struct, sys, zlib

w, h = 1920, 1080
rows = bytearray()
for y in range(h):
    rows.append(0)
    for x in range(w):
        k = (x + y) // 160
        rows += bytes(int(v * 255) for v in colorsys.hsv_to_rgb(k * 0.27 % 1, 0.85, 1.0 if k % 2 else 0.55))
part = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
open(sys.argv[1], "wb").write(
    b"\x89PNG\r\n\x1a\n"
    + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    + part(b"IDAT", zlib.compress(bytes(rows), 6))
    + part(b"IEND", b"")
)
