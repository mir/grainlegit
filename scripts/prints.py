"""The pictures that `scripts/perf pictures` compares: a made-up scene, printed in many ways.

To cover something new, add a line to `edits`. An edit is what `Edit` in renderer/src/edit.rs reads;
what is not in it is as usual. A line that an older commit doesn't know is still fine: it ignores the
settings that it does not have.
"""
import math
import re

SIZE = 720, 540


def scene():
    """Greys, colours, and tiles with thin straight lines, which show it if something bends."""
    width, height = SIZE
    pixels = bytearray()
    for y in range(height):
        for x in range(width):
            if y < height // 3:
                pixel = [255 * x // width] * 3
            elif y < 2 * height // 3:
                pixel = [int(128 + 110 * math.sin(2 * math.pi * x / width + k * 2.1)) for k in range(3)]
            elif math.hypot(x - 120, y - 450) < 30:
                pixel = [255, 250, 240]
            else:
                pixel = [20, 22, 30] if (x // 24 + y // 24) % 2 else [190, 150, 125]
            if x % 90 == 45 or y % 90 == 45:
                pixel = [235, 235, 230] if sum(pixel) < 380 else [25, 25, 25]
            pixels += bytes(pixel)
    return bytes(pixels)


def edits(paper_code):
    """Every edit by its name. Papers are numbered in the order of renderer/src/paper.rs."""
    papers = {name: number for number, name in enumerate(re.findall(r'^\s+id: "(\w+)"', paper_code, re.M), 1)}
    found = {}

    def add(name, film=None, frame=None, **rest):
        film = {"grain_colour": 0.25, "negative_stock": 1, **(film or {})}
        found[name] = {"edit": {"film": film, **rest}, **({"frame": frame} if frame else {})}

    lit = {"lit": True}
    for name, paper in papers.items():
        # Nothing bends a sheet that is flat, so these have to stay the same whatever moves the others.
        flat = {"wrinkles": 0}
        add(f"{name}-flat", {"paper": paper, "making": flat}, mount=lit)
        add(f"{name}-flat-border", {"paper": paper, "making": flat}, mount={**lit, "border": 12, "exposed": True, "tears": 2})
        add(f"{name}-plain", {"paper": paper}, mount=lit)
        add(f"{name}-border", {"paper": paper, "paper_contrast": 0.3, "paper_tone": 0.4},
            mount={**lit, "border": 12, "exposed": True, "tears": 2, "folds": 1, "dust": 3})
        add(f"{name}-folded", {"paper": paper, "paper_strength": 0.7},
            mount={**lit, "border": 6, "folds": 3, "folded": 4, "wear": 0.9})
        add(f"{name}-quarters", {"paper": paper}, mount={**lit, "folds": 2})
        # As swatches: no lamp, and the light spreads in passes of its own.
        add(f"{name}-swatch", {"paper": paper, "paper_size": 25, "grain": 1e-4})
        add(f"{name}-near", {"paper": paper, "paper_size": 60, "making": {"wrinkles": 2, "curl": 1.8, "uneven": 1.6}}, mount=lit)
        add(f"{name}-old", {"paper": paper}, mount={**lit, "border": 10, "aging": 3 if name in ("cotton", "linen", "wool") else 1, "age": 0.8})
        add(f"{name}-weak", {"paper": paper}, mount={**lit, "light": 0.4, "folds": 1, "border": 4})
    for name in ("cotton", "linen", "wool"):
        add(f"{name}-crumpled", {"paper": papers[name], "making": {"wrinkles": 3}}, mount={**lit, "border": 10})
    add("gloss-album", {"paper": papers["gloss"]}, mount={**lit, "border": 10, "aging": 2, "age": 0.9})
    add("platinum-chemistry", {"paper": papers["platinum"], "paper_palladium": 0.6, "paper_humidity": 40, "paper_press": 0.5,
                               "paper_coating": 2, "paper_tone": 0.5}, mount=lit)
    add("gloss-silver", {"paper": papers["gloss"], "paper_silver": 0.8, "paper_black": -0.5, "paper_gloss": 0.6}, mount=lit)
    add("linen-tile", {"paper": papers["linen"]}, frame=[2000, 1500], mount={**lit, "border": 10})
    for stock in range(12):
        add(f"stock-{stock}", {"negative_stock": stock, "stock_strength": 1.4, "development": 1.0, "filter": stock % 5})
    add("scan-tones", {"paper_contrast": 0.4, "paper_tone": 0.3, "paper_black": 0.2})
    add("no-film", {"grain": 0, "negative_stock": 0}, adjust={"light": [0.5, 0.1, -0.3, 0.2], "tones": [0.2, 0, 0, 0.8]})
    add("grain-tone", {"grain_strength": 1.6, "grain_tone": 0.7, "grain_size": 2, "exposure": -1})
    add("scan-optics", {"scan_blur": 1.2, "scan_aperture": 2})
    lens = {"aperture": 1.4, "vignette": -2, "glow": 0.5, "haze": 0.06, "softness": 0.6, "warmth": 0.3, "saturation": -0.4}
    add("lens", lens=lens)
    add("lens-paper", {"paper": papers["cinema"]}, lens={**lens, "aperture": 2}, mount={**lit, "border": 10})
    return found
