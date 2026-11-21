"""Package generated artwork as Windows ICO/PNG using scripts/visual-requirements.txt."""
from io import BytesIO
from pathlib import Path
import struct
from PIL import Image

ROOT = Path(__file__).resolve().parent
SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)

def render(master, size):
    with Image.open(master) as image:
        image = image.convert("RGBA").resize((size, size), Image.Resampling.LANCZOS)
    out = BytesIO()
    image.save(out, format="PNG", optimize=False, compress_level=9)
    return out.getvalue()

for name in ("app", "file"):
    images = [(size, render(ROOT / (f"{name}-small.png" if size <= 32 else f"{name}-master.png"), size)) for size in SIZES]
    offset = 6 + 16 * len(images)
    entries = []
    for size, png in images:
        entries.append(struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(png), offset))
        offset += len(png)
    (ROOT / f"{name}.ico").write_bytes(struct.pack("<HHH", 0, 1, len(images)) + b"".join(entries) + b"".join(png for _, png in images))
    (ROOT / f"{name}-64.png").write_bytes(next(png for size, png in images if size == 64))

# The caption draws at 20 logical points. Keep enough pixels for high DPI
# without embedding the full-resolution source artwork in the executable.
(ROOT / "app-caption.png").write_bytes(render(ROOT / "app-small.png", 96))
