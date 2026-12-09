#!/usr/bin/env python3
"""UI audit of tinyeditor: a picture of every fixed scene in the Light and the Dark theme,
read back with OCR and checked.

  slot cargo build -p tiny-app --features scripted
  AUDIT_TMP=../.octocode/tmp/ui-audit python3 scripts/ui-audit.py target/debug/tinyeditor

The binary must be built with `--features scripted`. The window must stay on show while the
script runs: a hidden window gets no frames, and such a run is tried again, then reported as
`hidden`. Needs Pillow, numpy and `tesseract` on the PATH. `ONLY=empty,gallery` runs some
scenes and `THEMES=Dark` one theme.

Checks on each picture:
  words     the words the scene must show are read back from it
  overlap   no two words are drawn over each other
  edge      no word touches the edge of the window (cut text)
  borders   no two hairlines lie side by side (a doubled border)
  contrast  the word with the least contrast against what is behind it (a low value is
            listed, not failed: OCR measures thin text weaker than it is)
  centered  in a scene with a centered composition: its parts share one center line, in
            the middle of their pane

Output: a Markdown table on standard output; the pictures, the OCR words and one contact
sheet per theme in the output folder (`$AUDIT_TMP/audit`, or a temporary folder).
"""
import csv
import io
import os
import pathlib
import subprocess
import sys
import tempfile
import time

import numpy as np
from PIL import Image, ImageOps

THEMES = ("Light", "Dark")
WINDOW_WIDTH = 1280  # the window's width in points: a picture is this wide times the display's scale
OCR_SCALE = 3  # interface text is 11 to 13 points: read at three pixels a point
RUN_SECONDS = 45
TRIES = 3

# name: (the run's TINYEDITOR_SMOKE_* variables, words the picture must show)
SCENES = {
    "empty": ({}, ["tinyeditor", "By Octocode", "Go to File", "Show All Commands"]),
    "gallery": ({"GALLERY": "1"}, ["Hero", "Title", "background", "accent"]),
    "editor": ({"FILE": "src/lib.rs", "VIEW": "files"}, ["lib.rs", "pub fn", "docs"]),
    "markdown": ({"FILE": "docs/notes.md", "VIEW": "files"}, ["Notes", "bold", "Preview"]),
    "page": ({"FILE": "page.html", "VIEW": "files"}, ["Hello", "Preview", "target", "run.log"]),
    "module": ({"FILE": "plugin.wasm"}, ["Read-only", "module", "export", "tiny_alloc"]),
    "diff": ({"SELECT": "src/lib.rs", "VIEW": "scm"}, ["Changes", "Commit", "lib.rs"]),
    "diff-split": ({"SELECT": "src/lib.rs", "VIEW": "scm", "SPLIT": "1"}, ["Changes", "lib.rs"]),
    "files-overlay": ({"OVERLAY": "files", "QUERY": "lib"}, ["lib.rs"]),
    "commands-overlay": ({"OVERLAY": "commands", "QUERY": "term"}, ["Terminal"]),
    "themes-overlay": ({"OVERLAY": "themes"}, ["Dark", "Light", "Dracula"]),
    "branches-overlay": ({"OVERLAY": "branches"}, ["main"]),
    "editor-menu": ({"FILE": "src/lib.rs", "MENU": "editor"}, ["Copy", "Paste"]),
    "file-menu": ({"VIEW": "files", "MENU": "file:src/lib.rs"}, ["Open", "Copy"]),
    "tab-menu": ({"FILE": "src/lib.rs", "MENU": "tab:0"}, ["Close"]),
    "problems": ({"FILE": "src/lib.rs", "ACTION": "problems"}, ["Problems"]),
    "settings": ({"ACTION": "key:cmd+,"}, ["Settings"]),
    "agent": ({"ACTION": "open-agent"}, []),
    "plugins": ({"VIEW": "plugins"}, ["Plugins"]),
    "welcome": ({"ACTION": "welcome"}, ["tinyeditor", "Start", "Open Folder"]),
    "processes": ({"ACTION": "process-explorer"}, []),
    "split-terminal": ({"ACTION": "split-terminal"}, ["Terminal"]),
    "commit": ({"FILE": "src/lib.rs", "ACTION": "show-commit"}, ["base"]),
}


def fixture(root):
    """A small repository: one commit, then a changed file, an ignored folder and a new file."""
    (root / "src").mkdir(parents=True)
    (root / "docs").mkdir()
    (root / "target/debug").mkdir(parents=True)
    body = "".join(
        f"pub fn f_{i}(x: u32) -> u32 {{\n    let y = x * 2; // step {i}\n    y + {i}\n}}\n\n"
        for i in range(60)
    )
    (root / "src/lib.rs").write_text(body)
    (root / "docs/notes.md").write_text("# Notes\n\nSome **bold** text.\n\n- one\n- two\n")
    (root / "page.html").write_text("<!doctype html>\n<html>\n<body><h1>Hello</h1></body>\n</html>\n")
    module = pathlib.Path(__file__).resolve().parent.parent / "examples/plugin-todo/plugin.wasm"
    (root / "plugin.wasm").write_bytes(module.read_bytes())
    (root / ".gitignore").write_text("target/\n*.log\n")
    (root / "target/debug/out.txt").write_text("built\n")
    (root / "run.log").write_text("noise\n")

    def git(*args):
        subprocess.run(["git", *args], cwd=root, check=True, capture_output=True)

    git("init", "-q", "-b", "main", ".")
    git("config", "user.name", "audit")
    git("config", "user.email", "audit@example.invalid")
    git("config", "commit.gpgsign", "false")
    git("add", "-A")
    git("commit", "-qm", "base")
    (root / "src/lib.rs").write_text(body.replace("let y = x * 2;", "let y = x.wrapping_mul(3);", 20))
    (root / "new.txt").write_text("new\n")


def shoot(binary, work, theme, name, smoke):
    """Runs one scene and returns its picture's path, or None when the window got no frames."""
    home = work / f"home-{theme}-{name}"
    home.mkdir()
    (home / "config.toml").write_text(f'theme = "{theme}"\n')
    picture = work / "audit" / f"{name}-{theme.lower()}.png"
    env = dict(os.environ, TINYEDITOR_HOME=str(home), TINYEDITOR_SMOKE=str(picture))
    env.update({f"TINYEDITOR_SMOKE_{key}": value for key, value in smoke.items()})
    for _ in range(TRIES):
        with open(work / "audit" / f"{name}-{theme.lower()}.log", "w") as log:
            run = subprocess.Popen(
                [binary, "--trust", str(work / "ws")], env=env, stdout=log, stderr=log, cwd=work
            )
            deadline = time.time() + RUN_SECONDS
            while run.poll() is None and time.time() < deadline:
                time.sleep(0.2)
                if picture.exists() and picture.stat().st_size > 0:
                    deadline = min(deadline, time.time() + 3)  # written: let it close itself
            if run.poll() is None:
                run.kill()
                run.wait()
        if picture.exists() and picture.stat().st_size > 0:
            return picture
    return None


def read_words(image):
    """The words tesseract reads on the picture: (text, left, top, right, bottom), in pixels."""
    gray = ImageOps.grayscale(image)
    if np.asarray(gray).mean() < 128:
        gray = ImageOps.invert(gray)  # tesseract reads dark text on a light ground better
    zoom = OCR_SCALE * WINDOW_WIDTH / image.width
    big = gray.resize((round(gray.width * zoom), round(gray.height * zoom)), Image.LANCZOS)
    data = io.BytesIO()
    big.save(data, "PNG")
    out = subprocess.run(
        ["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
        input=data.getvalue(), capture_output=True, check=True,
    ).stdout.decode("utf-8", "replace")
    words = []
    for row in csv.DictReader(io.StringIO(out), delimiter="\t", quoting=csv.QUOTE_NONE):
        text = (row.get("text") or "").strip()
        if row.get("level") != "5" or len(text) < 2 or float(row["conf"]) < 50:
            continue
        left, top = int(row["left"]) / zoom, int(row["top"]) / zoom
        words.append((text, left, top, left + int(row["width"]) / zoom,
                      top + int(row["height"]) / zoom))
    return words


def squash(text):
    return "".join(ch for ch in text.lower() if ch.isalnum())


def overlaps(words):
    """Pairs of words whose boxes cover a third of the smaller one."""
    found = []
    for at, (text, l, t, r, b) in enumerate(words):
        for other, ol, ot, orr, ob in words[at + 1:]:
            width, height = min(r, orr) - max(l, ol), min(b, ob) - max(t, ot)
            smaller = min((r - l) * (b - t), (orr - ol) * (ob - ot))
            if width > 0 and height > 0 and width * height > smaller / 3:
                found.append(f"{text}/{other}")
    return found


def doubled_borders(pixels, scale):
    """Hairlines side by side: along 150 points, a line one pixel (or one point) thick right
    after another, with flat color before and after. A shadow, which changes on every row,
    is not one."""
    found = []
    for axis, name in ((0, "row"), (1, "column")):
        grid = pixels if axis == 0 else pixels.transpose(1, 0, 2)
        edge = (grid[1:] != grid[:-1]).any(axis=2)
        for thick in sorted({1, round(scale)}):
            rows = len(edge) - 2 * thick - 2
            for at in range(1, rows):
                line = edge[at] & edge[at + thick] & edge[at + 2 * thick]
                line &= ~edge[at - 1] & ~edge[at + 2 * thick + 1]
                for between in range(1, thick):
                    line &= ~edge[at + between] & ~edge[at + thick + between]
                run = best = 0
                for on in line:
                    run = run + 1 if on else 0
                    best = max(best, run)
                if best >= 150 * scale:
                    found.append(f"{name} {round((at + 1) / scale)}pt")
    return sorted(set(found))


def luminance(color):
    channel = [c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4
               for c in (float(v) / 255 for v in color[:3])]
    return 0.2126 * channel[0] + 0.7152 * channel[1] + 0.0722 * channel[2]


def least_contrast(pixels, words):
    """The word that stands out least from what is behind it, and its WCAG ratio."""
    worst = (99.0, "")
    for text, l, t, r, b in words:
        box = pixels[int(t):int(b) + 1, int(l):int(r) + 1].reshape(-1, pixels.shape[2])
        if len(box) < 12:
            continue
        ground = np.median(box, axis=0)
        distance = np.abs(box.astype(float) - ground).sum(axis=1)
        if distance.max() == 0:
            continue
        # The core of the strokes: an OCR box often holds more ground than the word needs.
        ink = box[distance >= 0.95 * distance.max()].mean(axis=0)
        a, b_ = luminance(ground), luminance(ink)
        ratio = (max(a, b_) + 0.05) / (min(a, b_) + 0.05)
        worst = min(worst, (ratio, text))
    return worst


def off_center(pixels, words, scale):
    """For the empty editor: how far (in points) the name, its line and the mark sit from the
    middle of the pane. None when the name is not on the picture."""
    def line(*parts):
        hits = [w for w in words if squash(w[0]) in parts]
        return (min(w[1] for w in hits), min(w[2] for w in hits),
                max(w[3] for w in hits), max(w[4] for w in hits)) if hits else None

    name, by = line("tinyeditor"), line("by", "octocode")
    if not name or not by:
        return None
    middle, above = int((name[0] + name[2]) / 2), max(int(name[1] - 4 * scale), 0)
    ground = pixels[above, middle]
    same = (pixels[above] == ground).all(axis=1)
    left = right = middle
    while left > 0 and same[left - 1]:
        left -= 1
    while right < len(same) - 1 and same[right + 1]:
        right += 1
    pane = (left + right) / 2
    # The mark: what is not the ground between the line under the name and the first command
    # (whose keycaps start a few points above its text).
    below = [w[2] for w in words
             if w[2] > by[3] + 2 * scale and abs((w[1] + w[3]) / 2 - pane) < 130 * scale]
    last = min(below) - 8 * scale if below else by[3] + 70 * scale
    band = pixels[int(by[3] + 2 * scale):int(last), left:right + 1]
    columns = np.where((band != ground).any(axis=2).any(axis=0))[0]
    parts = {"name": (name[0] + name[2]) / 2, "line": (by[0] + by[2]) / 2}
    if len(columns):
        parts["mark"] = left + (columns[0] + columns[-1]) / 2
    return {part: round(float(center - pane) / scale, 1) for part, center in parts.items()}


def contact_sheet(pictures, path, columns=4, width=480):
    tiles = [Image.open(p).convert("RGB") for p in pictures]
    if not tiles:
        return
    height = int(width * tiles[0].height / tiles[0].width)
    rows = (len(tiles) + columns - 1) // columns
    sheet = Image.new("RGB", (columns * width, rows * height), (128, 128, 128))
    for at, tile in enumerate(tiles):
        sheet.paste(tile.resize((width, height), Image.LANCZOS),
                    ((at % columns) * width, (at // columns) * height))
    sheet.save(path)


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: ui-audit.py <tinyeditor built with --features scripted>")
    binary = str(pathlib.Path(sys.argv[1]).resolve())
    root = os.environ.get("AUDIT_TMP")
    work = pathlib.Path(tempfile.mkdtemp(prefix="tinyeditor-audit.", dir=root)).resolve()
    (work / "audit").mkdir()
    fixture(work / "ws")
    only = [name for name in os.environ.get("ONLY", "").split(",") if name]
    themes = [theme for theme in THEMES if theme in os.environ.get("THEMES", ",".join(THEMES))]
    print("| Scene | Theme | Words read | Missing | Overlap | Edge | Doubled borders | Least contrast | Off center |")
    print("|---|---|---|---|---|---|---|---|---|")
    failed = 0
    for theme in themes:
        shown = []
        for name, (smoke, wanted) in SCENES.items():
            if only and name not in only:
                continue
            picture = shoot(binary, work, theme, name, smoke)
            if picture is None:
                print(f"| {name} | {theme} | hidden | | | | | | |", flush=True)
                failed += 1
                continue
            shown.append(picture)
            image = Image.open(picture).convert("RGB")
            pixels, scale = np.asarray(image), image.width / WINDOW_WIDTH
            words = read_words(image)
            picture.with_suffix(".words.txt").write_text(
                "\n".join(f"{l:.0f},{t:.0f},{r:.0f},{b:.0f}\t{text}" for text, l, t, r, b in words))
            read = squash(" ".join(word[0] for word in words))
            missing = [word for word in wanted if squash(word) not in read]
            over = overlaps(words)
            # OCR boxes are a little larger than their words: only one on the last pixel counts.
            cut = [w[0] for w in words if w[1] < 1 or w[2] < 1
                   or w[3] > image.width - 1 or w[4] > image.height - 1]
            borders = doubled_borders(pixels, scale)
            ratio, weakest = least_contrast(pixels, words)
            centers = off_center(pixels, words, scale) if name == "empty" else None
            bad_center = centers is not None and any(abs(off) > 1.5 for off in centers.values())
            failed += bool(missing or over or cut or borders or bad_center)
            cell = lambda items: ", ".join(items[:4]) + (" …" if len(items) > 4 else "") or "none"
            print(f"| {name} | {theme} | {len(words)} | {cell(missing)} | {cell(over)} | {cell(cut)} "
                  f"| {cell(borders)} | {ratio:.1f} `{weakest}` | {centers if centers else ''} |", flush=True)
        contact_sheet(shown, work / "audit" / f"sheet-{theme.lower()}.png")
    print(f"\nPictures, OCR words and contact sheets: {work / 'audit'}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
