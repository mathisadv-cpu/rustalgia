"""Dessine l'icône de Rustalgia : un diaphragme à six lames, entre rouille et vert-de-gris."""
import math
from pathlib import Path
from PIL import Image, ImageDraw
S = 1024
im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(im)
d.rounded_rectangle((32, 32, S - 32, S - 32), 210, fill="#1E1916")
c, R, r = S / 2, 372, 150
cols = ["#E07A45", "#C9602F", "#A94A20", "#7DBBA8", "#5A9A88", "#EE9A66"]
at = lambda rad, a: (c + rad * math.cos(a), c + rad * math.sin(a))
for i in range(6):
    a, b = math.radians(60 * i), math.radians(60 * (i + 1))
    arc = [at(R, a + (b - a) * t / 24 + 0.42) for t in range(25)]
    d.polygon([at(r, a), *arc, at(r, b)], fill=cols[i])
    d.line([at(r, a), arc[0]], fill="#1E1916", width=14)
d.polygon([at(r - 5, math.radians(60 * i)) for i in range(6)], fill="#F7E8D4")
here = Path(__file__).parent
im.resize((512, 512), Image.LANCZOS).save(here / "icon.png")
im.save(here / "icon.ico", sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])
