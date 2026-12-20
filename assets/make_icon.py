"""Dessine l'icône d'OpenHamp (assets/openhamp.png en 256 px et assets/openhamp.ico).

Un bouton d'ampli crème façon « tête de poulet » sur une plaque bois sombre,
entouré d'un arc de gain orange. Lancer : python assets/make_icon.py
"""

import math
import random
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

S = 1024
here = Path(__file__).parent


def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(len(a)))


def wood(size):
    img = Image.new("RGB", (size, size))
    px = img.load()
    rnd = random.Random(7)
    waves = [(rnd.uniform(0.004, 0.02), rnd.uniform(0, 6.3), rnd.uniform(4, 14)) for _ in range(6)]
    dark, light = (58, 34, 20), (124, 76, 42)
    for y in range(size):
        for x in range(size):
            v = y + sum(a * math.sin(x * f + p) for f, p, a in waves)
            t = 0.5 + 0.5 * math.sin(v * 0.11) * math.sin(v * 0.023 + 1.3)
            px[x, y] = lerp(dark, light, t * 0.8)
    return img


def main():
    out = Image.new("RGBA", (S, S), (0, 0, 0, 0))

    # Plaque arrondie en bois, avec ombre.
    mask = Image.new("L", (S, S), 0)
    m = 56
    ImageDraw.Draw(mask).rounded_rectangle([m, m, S - m, S - m], radius=200, fill=255)
    shadow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle([m, m + 18, S - m, S - m + 18], radius=200, fill=(0, 0, 0, 150))
    out.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(18)))
    plate = wood(S).convert("RGBA")
    # Vignette pour donner du relief.
    vig = Image.new("L", (S, S), 0)
    ImageDraw.Draw(vig).ellipse([-200, -200, S + 200, S + 200], fill=255)
    vig = vig.filter(ImageFilter.GaussianBlur(160))
    dark = Image.new("RGBA", (S, S), (20, 10, 4, 255))
    plate = Image.composite(plate, dark, vig)
    out.paste(plate, (0, 0), mask)
    d = ImageDraw.Draw(out)
    d.rounded_rectangle([m, m, S - m, S - m], radius=200, outline=(255, 214, 150, 60), width=6)

    c = S / 2
    # Arc de gain : graduations orange de 7 h à 5 h, allumées jusqu'à ~2 h.
    r_out, r_in = 400, 352
    for i in range(23):
        a = math.radians(135 + i * 270 / 22)
        on = i <= 17
        col = (255, 150, 40, 255) if on else (255, 220, 180, 70)
        w = 26 if on else 18
        p0 = (c + r_in * math.cos(a), c + r_in * math.sin(a))
        p1 = (c + r_out * math.cos(a), c + r_out * math.sin(a))
        d.line([p0, p1], fill=col, width=w)

    # Halo orange sous le bouton.
    glow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(glow).ellipse([c - 300, c - 300, c + 300, c + 300], fill=(255, 120, 20, 90))
    out.alpha_composite(glow.filter(ImageFilter.GaussianBlur(40)))

    # Bouton : jupe noire puis corps crème.
    d = ImageDraw.Draw(out)
    shadow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).ellipse([c - 270, c - 250, c + 270, c + 290], fill=(0, 0, 0, 170))
    out.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(22)))
    d = ImageDraw.Draw(out)
    d.ellipse([c - 270, c - 270, c + 270, c + 270], fill=(24, 22, 20, 255))
    for i in range(48):
        a = i * math.tau / 48
        d.line([(c + 250 * math.cos(a), c + 250 * math.sin(a)), (c + 270 * math.cos(a), c + 270 * math.sin(a))],
               fill=(60, 56, 52, 255), width=8)
    body = 205
    for k in range(40):
        t = k / 39
        r = body * (1 - t * 0.12)
        col = lerp((214, 196, 160), (250, 238, 212), t)
        off = -t * 18
        d.ellipse([c - r + off * 0.4, c - r + off, c + r + off * 0.4, c + r + off], fill=col + (255,))

    # Repère du bouton, pointé vers 2 h (gain élevé).
    a = math.radians(135 + 17 * 270 / 22)
    tip = (c + 190 * math.cos(a), c + 190 * math.sin(a))
    base = (c + 40 * math.cos(a), c + 40 * math.sin(a))
    d.line([base, tip], fill=(30, 26, 22, 255), width=34)
    d.ellipse([tip[0] - 17, tip[1] - 17, tip[0] + 17, tip[1] + 17], fill=(30, 26, 22, 255))

    sizes = [(s, s) for s in (16, 24, 32, 48, 64, 128, 256)]
    out.save(here / "openhamp.ico", sizes=sizes)
    out.resize((256, 256), Image.LANCZOS).save(here / "openhamp.png")


if __name__ == "__main__":
    main()
