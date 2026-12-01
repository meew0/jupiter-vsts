"""Renders the wordmark for the panel.

    python3 assets/logo/raster.py

Reads assets/logo/k-space.svg (drawn by hand from what extend.py makes) and writes
assets/logo/k-space@1x.png, @2x and @3x: white with the letters in the alpha channel, so the
panel can give them its own ink, at exactly the size they are shown on a display of that pixel
density. The panel shows the logo HEIGHT points high (`LOGO` in src/editor.rs has the size).

Needs rsvg-convert and Pillow.
"""
import io, os, subprocess
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
HEIGHT = 20

sizes = []
for scale in (1, 2, 3):
    png = subprocess.run(["rsvg-convert", "-h", str(HEIGHT * scale), os.path.join(HERE, "k-space.svg")],
                         capture_output=True, check=True).stdout
    alpha = Image.open(io.BytesIO(png)).convert("RGBA").getchannel("A")
    out = Image.new("RGBA", alpha.size, (255, 255, 255, 0))
    out.putalpha(alpha)
    out.save(os.path.join(HERE, f"k-space@{scale}x.png"), optimize=True)
    sizes.append(alpha.size)
print(sizes)
