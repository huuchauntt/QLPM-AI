#!/usr/bin/env python3
"""Render the QLPM-AI app icon (qlpm-ai.png + qlpm-ai.ico).

Design (mirrors qlpm-ai.svg): rounded teal tile in the teacher-UI teal
(#209fbd -> #0f5e78), a bold white "Q" ring around a 2x2 grid of
classroom machines, and a yellow (#ffd467) Q tail. The 16px and 24px
frames use a simplified variant (thicker ring, single yellow dot instead
of the grid) so the tray/taskbar icon stays readable at small sizes.

Requires Pillow. Usage: python3 assets/make_icon.py
"""
import io
import struct
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
SIZES = [16, 24, 32, 48, 64, 128, 256]
SS = 1024  # supersample canvas, downscaled per frame


def lerp(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def render(size: int) -> Image.Image:
    img = Image.new("RGBA", (SS, SS), (0, 0, 0, 0))
    # Diagonal teal gradient, masked to a rounded tile.
    top, bottom = (0x20, 0x9F, 0xBD), (0x0F, 0x5E, 0x78)
    grad = Image.new("RGBA", (SS, SS))
    gd = ImageDraw.Draw(grad)
    for y in range(SS):
        gd.line([(0, y), (SS, y)], fill=lerp(top, bottom, y / SS) + (255,))
    mask = Image.new("L", (SS, SS), 0)
    md = ImageDraw.Draw(mask)
    inset = SS * 2 // 256
    md.rounded_rectangle(
        [inset, inset, SS - inset - 1, SS - inset - 1],
        radius=SS * 56 // 256,
        fill=255,
    )
    img.paste(grad, (0, 0), mask)
    d = ImageDraw.Draw(img)
    u = SS / 256.0  # design units (SVG viewBox) -> pixels
    small = size <= 24
    ring_w = (34 if small else 30) * u
    cx = cy = 118 * u
    r = 60 * u
    # White disc, then punch the gradient back through the middle so the
    # Q ring is truly hollow (Pillow ellipse outlines fill at this width).
    r_out = r + ring_w / 2
    d.ellipse([cx - r_out, cy - r_out, cx + r_out, cy + r_out],
              fill=(255, 255, 255, 255))
    r_in = r - ring_w / 2
    hole = Image.new("L", (SS, SS), 0)
    ImageDraw.Draw(hole).ellipse(
        [cx - r_in, cy - r_in, cx + r_in, cy + r_in], fill=255)
    img.paste(grad, (0, 0), hole)
    d = ImageDraw.Draw(img)
    if small:
        dr = 17 * u
        d.ellipse([cx - dr, cy - dr, cx + dr, cy + dr], fill=(0xFF, 0xD4, 0x67, 255))
    else:
        cells = [
            (87, 87, (0xA6, 0xD9, 0xE5, 255)),
            (121, 87, (255, 255, 255, 255)),
            (87, 121, (255, 255, 255, 255)),
            (121, 121, (0xFF, 0xD4, 0x67, 255)),
        ]
        for x, y, color in cells:
            d.rounded_rectangle(
                [x * u, y * u, (x + 28) * u, (y + 28) * u], radius=6 * u, fill=color
            )
    # Q tail (drawn last so it crosses the ring like a Q).
    tail_w = 28 * u
    d.line(
        [(160 * u, 160 * u), (190 * u, 190 * u)],
        fill=(0xFF, 0xD4, 0x67, 255),
        width=round(tail_w),
    )
    for x, y in [(160, 160), (190, 190)]:  # round caps
        cr = tail_w / 2
        d.ellipse([x * u - cr, y * u - cr, x * u + cr, y * u + cr],
                  fill=(0xFF, 0xD4, 0x67, 255))
    return img.resize((size, size), Image.LANCZOS)


def png_bytes(img: Image.Image) -> bytes:
    buf = io.BytesIO()
    img.save(buf, format="PNG", optimize=True)
    return buf.getvalue()


def main() -> None:
    frames = {size: render(size) for size in SIZES}
    (HERE / "qlpm-ai.png").write_bytes(png_bytes(frames[256]))
    # PNG-in-ICO (supported since Windows Vista): one PNG per frame.
    payloads = [png_bytes(frames[size]) for size in SIZES]
    header = struct.pack("<HHH", 0, 1, len(SIZES))
    offset = len(header) + 16 * len(SIZES)
    entries = b""
    for size, payload in zip(SIZES, payloads):
        entries += struct.pack(
            "<BBBBHHII",
            0 if size == 256 else size,  # width (0 means 256)
            0 if size == 256 else size,  # height
            0,  # palette colors
            0,  # reserved
            1,  # color planes
            32,  # bits per pixel
            len(payload),
            offset,
        )
        offset += len(payload)
    (HERE / "qlpm-ai.ico").write_bytes(header + entries + b"".join(payloads))
    print(f"wrote qlpm-ai.png (256) and qlpm-ai.ico {SIZES}")


if __name__ == "__main__":
    main()
