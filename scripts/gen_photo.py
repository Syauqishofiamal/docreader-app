"""Makes a sample photo with camera EXIF data, for tests and the UI preview.

macOS only (uses `sips` to encode the JPEG). Writes:
  crates/doc-core/tests/fixtures/photo.jpg
  ui/samples/holiday_photo.jpg

The picture is drawn here (a sunset over hills); the camera name is made up,
and the location is a public landmark (Batu Caves, Kuala Lumpur).
"""
import math
import os
import struct
import subprocess
import tempfile
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
W, H = 1200, 800


def landscape_png():
    def mix(a, b, t):
        return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))

    sky_top, sky_low = (22, 34, 70), (244, 160, 92)
    far, near = (70, 60, 110), (28, 30, 52)
    sun_x, sun_y, sun_r = 820, 470, 70
    rows = []
    for y in range(H):
        row = bytearray([0])
        for x in range(W):
            c = mix(sky_top, sky_low, min(1.0, y / 520))
            d = math.hypot(x - sun_x, y - sun_y)
            if d < sun_r:
                c = (255, 226, 160)
            elif d < sun_r * 2.2:
                c = mix((255, 200, 130), c, (d - sun_r) / (sun_r * 1.2))
            if y > 470 + 60 * math.sin(x / 140) + 25 * math.sin(x / 47):
                c = far
            if y > 600 + 45 * math.sin(x / 210 + 1) + 15 * math.sin(x / 33):
                c = mix(near, (10, 12, 22), min(1.0, (y - 560) / 240))
            row += bytes(c)
        rows.append(bytes(row))
    raw = zlib.compress(b"".join(rows), 9)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", raw) + chunk(b"IEND", b""))


def ifd(start, entries):
    """One TIFF directory (little-endian) with its out-of-line values after it."""
    data_start = start + 2 + 12 * len(entries) + 4
    out, data = struct.pack("<H", len(entries)), b""
    for tag, kind, count, raw in entries:
        if len(raw) <= 4:
            out += struct.pack("<HHI", tag, kind, count) + raw.ljust(4, b"\0")
        else:
            out += struct.pack("<HHII", tag, kind, count, data_start + len(data))
            data += raw + (b"\0" if len(raw) % 2 else b"")
    return out + struct.pack("<I", 0) + data


def ascii_(tag, s):
    raw = s.encode() + b"\0"
    return (tag, 2, len(raw), raw)


def rationals(tag, values):
    raw = b"".join(struct.pack("<II", n, d) for n, d in values)
    return (tag, 5, len(values), raw)


def dms(value):
    d = int(value)
    m = int((value - d) * 60)
    s = round(((value - d) * 60 - m) * 60 * 100)
    return [(d, 1), (m, 1), (s, 100)]


def exif_segment():
    exif_at = 8
    exif_ifd = ifd(exif_at, [ascii_(0x9003, "2026:11:13 15:02:11")])
    gps_at = exif_at + len(exif_ifd)
    gps_ifd = ifd(gps_at, [
        (0, 1, 4, bytes([2, 3, 0, 0])),
        ascii_(1, "N"), rationals(2, dms(3.2379)),
        ascii_(3, "E"), rationals(4, dms(101.6840)),
    ])
    ifd0_at = gps_at + len(gps_ifd)
    ifd0 = ifd(ifd0_at, [
        ascii_(0x010F, "Pixelcam"),
        ascii_(0x0110, "Pixelcam P7"),
        (0x0112, 3, 1, struct.pack("<H", 1)),
        ascii_(0x0131, "Pixelcam Camera 4.2"),
        ascii_(0x0132, "2026:11:13 15:02:11"),
        (0x8769, 4, 1, struct.pack("<I", exif_at)),
        (0x8825, 4, 1, struct.pack("<I", gps_at)),
    ])
    tiff = b"II" + struct.pack("<HI", 42, ifd0_at) + exif_ifd + gps_ifd + ifd0
    body = b"Exif\0\0" + tiff
    return b"\xFF\xE1" + struct.pack(">H", len(body) + 2) + body


def without_app1(jpeg):
    """Drops any APP1 segments sips wrote, keeping everything else."""
    out, i = bytearray(jpeg[:2]), 2
    while i + 4 <= len(jpeg) and jpeg[i] == 0xFF and jpeg[i + 1] != 0xDA:
        length = struct.unpack(">H", jpeg[i + 2:i + 4])[0]
        if jpeg[i + 1] != 0xE1:
            out += jpeg[i:i + 2 + length]
        i += 2 + length
    return bytes(out + jpeg[i:])


def main():
    with tempfile.TemporaryDirectory() as tmp:
        png, jpg = os.path.join(tmp, "p.png"), os.path.join(tmp, "p.jpg")
        with open(png, "wb") as f:
            f.write(landscape_png())
        subprocess.run(["sips", "-s", "format", "jpeg", "-s", "formatOptions", "82", png, "--out", jpg],
                       check=True, capture_output=True)
        with open(jpg, "rb") as f:
            jpeg = without_app1(f.read())
    photo = jpeg[:2] + exif_segment() + jpeg[2:]
    for path in ("crates/doc-core/tests/fixtures/photo.jpg", "ui/samples/holiday_photo.jpg"):
        with open(os.path.join(ROOT, path), "wb") as f:
            f.write(photo)
        print("wrote", path, len(photo), "bytes")


if __name__ == "__main__":
    main()
