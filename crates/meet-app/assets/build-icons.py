# /// script
# dependencies = ["pillow==12.0.0", "resvg-py==0.2.3"]
# ///
"""Draws icon.ico, icon.icns and icon.png from icon.svg: `uv run build-icons.py`."""

import io
import re
from pathlib import Path

import resvg_py
from PIL import Image

HERE = Path(__file__).parent
DRAWING = (HERE / "icon.svg").read_text(encoding="utf-8")
SIMPLE = re.sub(r'<g id="voice".*?</g>', "", DRAWING, flags=re.DOTALL)


def draw(size: int) -> Image.Image:
    svg = SIMPLE if size <= 24 else DRAWING
    png = bytes(resvg_py.svg_to_bytes(svg_string=svg, width=size, height=size))
    return Image.open(io.BytesIO(png)).convert("RGBA")


def draw_for_macos(size: int) -> Image.Image:
    """Apple's icons leave a margin of a tenth around the shape."""
    shape = draw(round(size * 824 / 1024))
    icon = Image.new("RGBA", (size, size))
    margin = (size - shape.width) // 2
    icon.paste(shape, (margin, margin))
    return icon


windows = [draw(size) for size in (256, 128, 64, 48, 40, 32, 24, 20, 16)]
windows[0].save(
    HERE / "icon.ico",
    sizes=[icon.size for icon in windows],
    append_images=windows[1:],
)

macos = [draw_for_macos(size) for size in (1024, 512, 256, 128, 64, 32)]
macos[0].save(HERE / "icon.icns", append_images=macos[1:])

# For Linux.
draw(512).save(HERE / "icon.png")
