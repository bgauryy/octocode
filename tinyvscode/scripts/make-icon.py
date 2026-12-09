#!/usr/bin/env python3
"""Draws the tinyeditor icon, a robot of the Octocode octopus, and writes the files that carry it:

  crates/tiny-app/assets/icon/icon-256.png   embedded in the binary (window and Dock icon)
  scripts/macos/tinyeditor.icns              the app bundle's icon (macOS, needs iconutil)
  scripts/linux/tinyeditor.png               the desktop entry's icon

The empty editor draws the head, the glasses, the eyes and the tentacles in one color
(crates/tiny-ui/src/design/logo.rs): change one of those shapes here and there together.

Run from the tinyvscode folder: python3 scripts/make-icon.py   (needs Pillow)
"""
import math
import pathlib
import shutil
import subprocess
import tempfile

from PIL import Image, ImageDraw

S = 4096  # drawn large, then scaled down: smooth edges
ROOT = pathlib.Path(__file__).resolve().parent.parent

# The Octocode octopus's colors: coral on deep sea blue, with its round glasses.
SEA = (14, 34, 54, 255)
CORAL = (234, 112, 96, 255)
CORAL_DARK = (196, 82, 74, 255)
CORAL_LIGHT = (250, 168, 148, 255)
RIM = (18, 36, 56, 255)
LENS = (250, 240, 224, 255)
PUPIL = (24, 30, 46, 255)
STEEL = (206, 220, 232, 255)


def u(v):
    """A length in the 1024-unit design grid."""
    return v * S / 1024


def disc(draw, x, y, r, fill):
    draw.ellipse([u(x - r), u(y - r), u(x + r), u(y + r)], fill=fill)


def tentacle(draw, points, fill, thick=36, thin=15):
    """A tentacle along a cubic curve, tapering to its tip, with joint rivets along it."""
    (x0, y0), (x1, y1), (x2, y2), (x3, y3) = points
    steps = 160
    for at in range(steps + 1):
        t = at / steps
        a, b, c, d = (1 - t) ** 3, 3 * t * (1 - t) ** 2, 3 * t * t * (1 - t), t**3
        x = a * x0 + b * x1 + c * x2 + d * x3
        y = a * y0 + b * y1 + c * y2 + d * y3
        disc(draw, x, y, thick + (thin - thick) * t, fill)
    for t in (0.3, 0.52, 0.72, 0.9):
        a, b, c, d = (1 - t) ** 3, 3 * t * (1 - t) ** 2, 3 * t * t * (1 - t), t**3
        x = a * x0 + b * x1 + c * x2 + d * x3
        y = a * y0 + b * y1 + c * y2 + d * y3
        disc(draw, x, y, (thick + (thin - thick) * t) * 0.34, CORAL_LIGHT)


def draw_icon():
    # The right half's tentacles, mirrored for the left: the icon is symmetric.
    arms = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    draw = ImageDraw.Draw(arms)
    tentacle(draw, [(600, 640), (700, 720), (800, 790), (722, 842)], CORAL_DARK)
    tentacle(draw, [(540, 650), (552, 760), (610, 836), (548, 868)], CORAL_DARK)
    tentacle(draw, [(650, 580), (790, 560), (872, 470), (806, 392)], CORAL)
    tentacle(draw, [(630, 620), (760, 640), (868, 700), (826, 800)], CORAL)
    arms = Image.alpha_composite(arms, arms.transpose(Image.FLIP_LEFT_RIGHT))

    image = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    # The macOS icon shape: a rounded square inside the canvas.
    draw.rounded_rectangle([u(100), u(100), u(924), u(924)], radius=u(186), fill=SEA)
    image = Image.alpha_composite(image, arms)
    draw = ImageDraw.Draw(image)

    # The head: a round dome, wider at the cheeks.
    draw.ellipse([u(292), u(196), u(732), u(620)], fill=CORAL)
    draw.rounded_rectangle([u(322), u(470), u(702), u(680)], radius=u(104), fill=CORAL)
    # A robot's ear bolts, a brow seam with rivets, and a mouth grille.
    for x in (296, 728):
        disc(draw, x, 452, 30, STEEL)
        disc(draw, x, 452, 13, RIM)
    draw.arc([u(372), u(236), u(652), u(420)], 200, 340, fill=CORAL_DARK, width=int(u(10)))
    for x in (404, 620):
        disc(draw, x, 286, 9, CORAL_LIGHT)
    for x in (472, 512, 552):
        draw.rounded_rectangle(
            [u(x - 11), u(606), u(x + 11), u(644)], radius=u(7), fill=CORAL_DARK
        )
    # The round glasses and the eyes behind them.
    draw.line([(u(482), u(452)), (u(542), u(452))], fill=RIM, width=int(u(20)))
    # The pupils sit in the very middle of the lenses, with no glint: both eyes look straight
    # ahead and mirror each other.
    for x in (408, 616):
        disc(draw, x, 456, 104, RIM)
        disc(draw, x, 456, 82, LENS)
        disc(draw, x, 456, 44, PUPIL)
    return image


def main():
    icon = draw_icon()
    out = ROOT / "crates/tiny-app/assets/icon"
    out.mkdir(parents=True, exist_ok=True)
    icon.resize((256, 256), Image.LANCZOS).save(out / "icon-256.png", optimize=True)
    icon.resize((512, 512), Image.LANCZOS).save(ROOT / "scripts/linux/tinyeditor.png", optimize=True)
    if shutil.which("iconutil"):
        with tempfile.TemporaryDirectory() as tmp:
            iconset = pathlib.Path(tmp) / "tinyeditor.iconset"
            iconset.mkdir()
            for size in (16, 32, 128, 256, 512):
                icon.resize((size, size), Image.LANCZOS).save(iconset / f"icon_{size}x{size}.png")
                icon.resize((2 * size, 2 * size), Image.LANCZOS).save(
                    iconset / f"icon_{size}x{size}@2x.png"
                )
            target = ROOT / "scripts/macos/tinyeditor.icns"
            subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(target)], check=True)


if __name__ == "__main__":
    main()
