"""Draws the app icon (the web app's mark) in the formats the systems want:
cd server && uv run python ../apps/desktop/assets/icon.py"""

from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).parent
SIZE = 1024
OVER = 4  # drawn larger, then reduced: smooth edges

canvas = Image.new("RGBA", (SIZE * OVER, SIZE * OVER))
draw = ImageDraw.Draw(canvas)


def box(x: float, y: float, w: float, h: float, r: float, fill: str) -> None:
    scale = SIZE * OVER / 100
    draw.rounded_rectangle([round(v * scale) for v in (x, y, x + w, y + h)], round(r * scale), fill)


box(5, 5, 90, 90, 21, "#fdfcfa")
box(25, 24, 34, 52, 6, "#296b66")
box(64, 24, 11, 52, 4.5, "#a9c4c1")
for y, width in ((38, 20), (48, 20), (58, 12)):
    box(32, y, width, 4, 2, "#f4faf9")

icon = canvas.resize((SIZE, SIZE), Image.Resampling.LANCZOS)
icon.resize((512, 512), Image.Resampling.LANCZOS).save(HERE / "marginalia.png", optimize=True)
icon.save(HERE / "marginalia.icns")
icon.save(HERE / "marginalia.ico", sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])
