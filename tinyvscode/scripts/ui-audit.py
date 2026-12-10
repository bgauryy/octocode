#!/usr/bin/env python3
"""UI audit of tinyeditor: a picture of every fixed scene in the Light and the Dark theme,
read back with OCR and checked; and, for the scenes that move, a burst of pictures of the
window with its motion left on.

  slot cargo build -p tiny-app --features scripted
  AUDIT_TMP=../.octocode/tmp/ui-audit python3 scripts/ui-audit.py target/debug/tinyeditor

The binary must be built with `--features scripted`. The window must stay on show while the
script runs: a hidden window gets no frames, and such a run is tried again, then reported as
`hidden`. Needs Pillow, numpy and `tesseract` on the PATH. `ONLY=empty,gallery` runs some
scenes and `THEMES=Dark` one theme. A run takes no input from the mouse (the window lets
the pointer through), so a wheel turned over it does not scroll the picture.

Checks on each picture:
  words     the words the scene must show are read back from it
  overlap   no two words are drawn over each other
  edge      no word touches the edge of the window (cut text)
  borders   no two hairlines lie side by side (a doubled border)
  contrast  the word with the least contrast against what is behind it (a low value is
            listed, not failed: OCR measures thin text weaker than it is)
  centered  in a scene with a centered composition: its parts share one center line, in
            the middle of their pane
  motion    in a scene that says whether it moves: the frames the window drew by itself in
            two seconds, and the places that changed between six pictures 230 ms apart. A
            moving scene must draw at least MOVING_FPS frames a second and change somewhere
            in most pictures (a loader that stands still is broken); a still one must draw
            at most STILL_FPS and change nowhere (a finished chat that keeps drawing wastes
            the battery). In a scene with a sweeping label (the words that say what the
            agent is doing, with a band of light crossing them) the band's place is found
            in each picture and must travel at least SWEEP_TRAVEL points
  frame     the 95th percentile of the time a frame took (listed, not failed: the audit
            runs an unoptimized build)

Output: a Markdown table on standard output; the pictures, the OCR words and contact sheets
of twelve scenes each per theme in the output folder (`$AUDIT_TMP/audit`, or a temporary
folder).
"""
import concurrent.futures
import csv
import io
import os
import pathlib
import re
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
BURST_SECONDS = 75  # a run that watches its motion and takes a burst of pictures
TRIES = 3
BURST = 6  # pictures of a scene that says whether it moves
MOVING_FPS = 20  # loaders tick 30 times a second
SWEEP_TRAVEL = 24  # points the band of a sweeping label must cross within a burst
STILL_FPS = 4
CHANGED = 24  # the sum of a pixel's channel differences that counts as a change

# A structured agent profile, so the right panel shows the chat. Nothing connects to it.
CHAT_CONFIG = """
[agent]
default_profile = "local"

[agent.profiles.local]
kind = "api"
wire = "openai-chat"
base_url = "http://127.0.0.1:9/v1"
models = ["demo-model"]
"""

def scene(words=(), motion=None, chat=None, sweep=False, **smoke):
    """A scene: the run's TINYEDITOR_SMOKE_* variables, the words its picture must show,
    whether it moves ("moving", "still" or None for unchecked), whether a label in it sweeps
    and, for a scene of the chat, the state of the scripted conversation
    (`chat-demo:<state>`)."""
    if chat:
        smoke = dict(smoke, ACTION=";;".join([f"chat-demo:{chat}", *filter(None, [smoke.get("ACTION")])]))
    return {"smoke": smoke, "words": list(words), "motion": motion, "sweep": sweep,
            "config": CHAT_CONFIG if chat else ""}


SCENES = {
    "debugger-live": scene(["VARIABLES", "CALL STACK", "BREAKPOINTS", "answer", "41", "Debug Console"], FILE="main.js", ACTION="debugger-live"),
    "debugger-help": scene(["Debug with confidence", "JavaScript"], ACTION="debugger:help"),
    "debugger-inspect": scene(["BREAKPOINTS", "CALL STACK", "VARIABLES"], ACTION="debugger:inspect"),
    "debugger-output": scene(["Debuggee output", "discarded"], ACTION="debugger:output"),
    "debugger": scene(["Run and Debug", "Configure launch", "BREAKPOINTS", "CALL STACK", "VARIABLES"], ACTION="debugger"),
    "empty": scene(["tinyeditor", "By Octocode", "Go to File", "Show All Commands"]),
    # The design system on one page: every token and shared control.
    "gallery": scene(["Hero", "Title", "background", "accent", "Primary", "Danger", "Selected row",
                      "Word Wrap", "Pop-up", "Connecting"], GALLERY="1"),
    "gallery-end": scene(["Glyphs", "Icons"], GALLERY="1", ACTION="scroll:640,400,60"),
    "gallery-motion": scene(["Connecting"], motion="moving", sweep=True, GALLERY="1"),
    "editor": scene(["lib.rs", "pub fn", "docs"], FILE="src/lib.rs", VIEW="files"),
    "markdown": scene(["Notes", "bold", "Preview"], FILE="docs/notes.md", VIEW="files"),
    "page": scene(["doctype", "Preview", "page.html"], FILE="page.html", VIEW="files"),
    "module": scene(["Read-only", "module", "type", "param"], FILE="plugin.wasm"),
    "diff": scene(["Changes", "Commit", "lib.rs"], SELECT="src/lib.rs", VIEW="scm"),
    "diff-split": scene(["Changes", "lib.rs"], SELECT="src/lib.rs", VIEW="scm", SPLIT="1"),
    "search": scene(["wrapping_mul", "lib.rs"], VIEW="search", QUERY="wrapping"),
    "files-overlay": scene(["lib.rs"], OVERLAY="files", QUERY="lib"),
    "commands-overlay": scene(["Terminal"], OVERLAY="commands", QUERY="term"),
    "themes-overlay": scene(["Dark", "Light", "Dracula"], OVERLAY="themes"),
    "branches-overlay": scene(["main"], OVERLAY="branches"),
    "recent-overlay": scene([], OVERLAY="recent"),
    "symbols-overlay": scene([], OVERLAY="symbols", FILE="src/lib.rs"),
    "tasks-overlay": scene([], OVERLAY="tasks"),
    "profiles-overlay": scene([], OVERLAY="profiles"),
    "editor-menu": scene(["Copy", "Paste"], FILE="src/lib.rs", MENU="editor"),
    "file-menu": scene(["Open", "Copy"], VIEW="files", MENU="file:page.html"),
    "tab-menu": scene(["Close"], FILE="src/lib.rs", MENU="tab:0"),
    "problems": scene(["Problems"], FILE="src/lib.rs", ACTION="problems"),
    "settings": scene(["Settings"], ACTION="key:cmd+,"),
    "notifications": scene(["Installing rust-analyzer", "Show Output", "Cancel"], ACTION="notify-demo"),
    "plugins": scene(["Plugins"], VIEW="plugins"),
    "welcome": scene(["tinyeditor", "Start", "Open Folder"], ACTION="welcome"),
    "processes": scene([], ACTION="process-explorer"),
    "split-terminal": scene(["Terminal"], ACTION="split-terminal"),
    "commit": scene(["base"], FILE="src/lib.rs", ACTION="show-commit"),
    # The chat, in the right panel: every row of a finished turn, then each state of a live
    # one, with what must move in it.
    "chat-empty": scene(["What would you like to work on", "Summarize this workspace"], chat="empty"),
    "chat-done": scene(["serializer", "Copy", "Context", "Send"], motion="still", chat="done"),
    "chat-thinking": scene(["Thinking"], motion="moving", chat="thinking"),
    "chat-tool": scene(["Tasks", "In progress", "Request", "Find the commands table"],
                       motion="moving", chat="tool"),
    "chat-streaming": scene(["Responding"], motion="moving", chat="streaming"),
    "chat-ask": scene(["Allow once", "Deny", "Question", "Reply", "Waiting for approval"],
                      motion="still", chat="ask"),
    "chat-connecting": scene(["Connecting to agent"], motion="moving", chat="connecting"),
    "chat-stopping": scene(["Stopping response", "Awaiting outcome"], motion="moving", chat="stopping"),
    "chat-error": scene(["529", "Send"], chat="error"),
    "chat-stopped": scene(["Stopped", "Copy partial reply"], motion="still", chat="stopped"),
    "chat-auth": scene([], chat="auth"),
    "chat-draft": scene(["Explain how the flag is parsed"], chat="done",
                        ACTION="click:acp-input;;text:Explain how the flag is parsed"),
    "chat-sessions": scene(["Chat history", "Recent", "Archived"], chat="done", ACTION="click:ACP sessions"),
    "chat-model-menu": scene(["demo-model"], chat="done", ACTION="click:Session model"),
    "chat-activity": scene(["Activity", "Run the status tests"], chat="done", ACTION="click:Activity tab"),
    # The chat as an editor tab: the same conversation at the width of the editor.
    "chat-editor-top": scene(["Reasoning summary", "Tasks", "Completed", "Failed", "Denied",
                              "Find how status formats its rows"],
                             chat="done:editor", ACTION="scroll:640,300,-60"),
    # The reasoning and a tool's request and output, opened.
    "chat-editor-open": scene(["Request", "Output", "prints a table today", "path"], chat="done:editor",
                              ACTION="scroll:640,300,-60;;click:Reasoning summary;;"
                                     "click:acp-request:read;;click:acp-output:read"),
    # The end of the reply: a numbered list, a quote, a diagram and a picture.
    "chat-editor-end": scene(["Parse the flag", "The table stays the default", "serializer", "Context"],
                             chat="done:editor"),
    "chat-editor-tool": scene(["Tasks", "In progress"], motion="moving", chat="tool:editor"),
    "chat-editor-ask": scene(["Allow once", "Your input is needed", "Reply", "reason"], chat="ask:editor"),
}


def fixture(root):
    """A small repository: one commit, then a changed file, an ignored folder and a new file."""
    (root / "src").mkdir(parents=True)
    (root / "main.js").write_text("let answer = 41;\nanswer += 1;\nconsole.log(answer);\n")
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


def shoot(binary, work, theme, name, spec):
    """Runs one scene. Returns its pictures (one, or a burst) and what the run printed, or
    None when the window got no frames."""
    stem = f"{name}-{theme.lower()}"
    home = work / f"home-{stem}"
    home.mkdir()
    (home / "config.toml").write_text(f'theme = "{theme}"\n{spec["config"]}')
    picture = work / "audit" / f"{stem}.png"
    burst = [picture] + [picture.with_suffix(f".f{at}.png") for at in range(1, BURST)]
    pictures = burst if spec["motion"] else [picture]
    # The window lets the pointer through: the mouse of whoever is at the machine neither
    # scrolls nor hovers the picture. The same switch prints the frame times.
    env = dict(os.environ, TINYEDITOR_HOME=str(home), TINYEDITOR_SMOKE=str(picture),
               TINYEDITOR_TIMING="1", TINYEDITOR_BUDGET_INPUT="isolated")
    env.update({f"TINYEDITOR_SMOKE_{key}": value for key, value in spec["smoke"].items()})
    if spec["motion"]:
        env.update(TINYEDITOR_SMOKE_MOTION="1", TINYEDITOR_SMOKE_FRAMES=str(BURST))
    written = lambda: all(path.exists() and path.stat().st_size > 0 for path in pictures)
    log_path = work / "audit" / f"{stem}.log"
    for _ in range(TRIES):
        with open(log_path, "w") as log:
            run = subprocess.Popen(
                [binary, "--trust", str(work / "ws")], env=env, stdout=log, stderr=log, cwd=work
            )
            deadline = time.time() + (BURST_SECONDS if spec["motion"] else RUN_SECONDS)
            while run.poll() is None and time.time() < deadline:
                time.sleep(0.2)
                if written():
                    deadline = min(deadline, time.time() + 3)  # written: let it close itself
            if run.poll() is None:
                run.kill()
                run.wait()
        if written():
            return pictures, log_path.read_text(errors="replace")
    return None


def motion(pictures, log):
    """What moved: the frames a second the window drew by itself, and the places (in points)
    that changed between the pictures of the burst with the count of pictures each changed
    in. A place is a group of touching 8-point cells."""
    drawn = re.search(r"motion: (\d+) frames in (\d+) ms", log)
    fps = int(drawn[1]) * 1000 / max(int(drawn[2]), 1) if drawn else 0.0
    frames = [np.asarray(Image.open(path).convert("RGB")).astype(np.int16) for path in pictures]
    scale = frames[0].shape[1] / WINDOW_WIDTH
    cell = max(round(8 * scale), 1)
    rows, columns = frames[0].shape[0] // cell, frames[0].shape[1] // cell
    changes = []
    for before, after in zip(frames, frames[1:]):
        changed = np.abs(after - before).sum(axis=2) > CHANGED
        changes.append(changed[:rows * cell, :columns * cell]
                       .reshape(rows, cell, columns, cell).any(axis=(1, 3)))
    union = np.any(changes, axis=0)
    places, seen = [], np.zeros_like(union)
    for row, column in zip(*np.nonzero(union)):
        if seen[row, column]:
            continue
        seen[row, column] = True
        stack, cells = [(row, column)], []
        while stack:
            y, x = stack.pop()
            cells.append((y, x))
            for ny, nx in ((y + 1, x), (y - 1, x), (y, x + 1), (y, x - 1)):
                if 0 <= ny < rows and 0 <= nx < columns and union[ny, nx] and not seen[ny, nx]:
                    seen[ny, nx] = True
                    stack.append((ny, nx))
        ys, xs = [c[0] for c in cells], [c[1] for c in cells]
        times = sum(any(change[y, x] for y, x in cells) for change in changes)
        places.append((min(xs) * 8, min(ys) * 8, (max(xs) + 1) * 8, (max(ys) + 1) * 8, times))
    return fps, places


def sweep_travel(pictures, place):
    """How far (in points) the band of a sweeping label moves across the pictures of a
    burst: in each, the column of `place` that differs most from the label at rest (the
    median of the burst)."""
    frames = [np.asarray(Image.open(path).convert("RGB")).astype(np.int16) for path in pictures]
    scale = frames[0].shape[1] / WINDOW_WIDTH
    left, top, right, bottom = (round(edge * scale) for edge in place[:4])
    crops = [frame[top:bottom, left:right].sum(axis=2) for frame in frames]
    rest = np.median(crops, axis=0)
    window = np.ones(max(round(8 * scale), 1))
    peaks = []
    for crop in crops:
        lit = np.abs(crop - rest).sum(axis=0)
        if lit.max() > 0:
            peaks.append(int(np.convolve(lit, window, "same").argmax()) / scale)
    return max(peaks) - min(peaks) if len(peaks) > 1 else 0.0


def frame_time(log):
    """The slowest 95th percentile among the frame reports of a run, in milliseconds."""
    found = re.findall(r"([\d.]+) ms at the 95th percentile", log)
    return max(map(float, found)) if found else None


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


def contact_sheet(pictures, path, columns=4, width=640):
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


def analyse(name, spec, pictures, log):
    """Checks the pictures of one scene. Returns its row's cells and whether it failed."""
    picture = pictures[0]
    image = Image.open(picture).convert("RGB")
    pixels, scale = np.asarray(image), image.width / WINDOW_WIDTH
    words = read_words(image)
    picture.with_suffix(".words.txt").write_text(
        "\n".join(f"{l:.0f},{t:.0f},{r:.0f},{b:.0f}\t{text}" for text, l, t, r, b in words))
    read = squash(" ".join(word[0] for word in words))
    missing = [word for word in spec["words"] if squash(word) not in read]
    over = overlaps(words)
    # OCR boxes are a little larger than their words: only one on the last pixel counts.
    cut = [w[0] for w in words if w[1] < 1 or w[2] < 1
           or w[3] > image.width - 1 or w[4] > image.height - 1]
    borders = doubled_borders(pixels, scale)
    ratio, weakest = least_contrast(pixels, words)
    centers = off_center(pixels, words, scale) if name == "empty" else None
    bad_center = centers is not None and any(abs(off) > 1.5 for off in centers.values())
    moved, bad_motion = "", False
    if spec["motion"]:
        fps, places = motion(pictures, log)
        steady = [place for place in places if place[4] >= (BURST - 1) // 2 + 1]
        if spec["motion"] == "moving":
            bad_motion = fps < MOVING_FPS or not steady
        else:
            bad_motion = fps > STILL_FPS or bool(places)
        where = "; ".join(f"{x},{y} {r - x}x{b - y}" for x, y, r, b, _ in places[:3])
        swept = ""
        if spec["sweep"]:
            # A sweeping label is a wide, low place: the band crosses it.
            labels = [place for place in places if place[2] - place[0] >= 48 and place[3] - place[1] <= 32]
            travel = max((sweep_travel(pictures, place) for place in labels), default=0.0)
            bad_motion = bad_motion or travel < SWEEP_TRAVEL
            swept = f", sweep travels {travel:.0f} pt"
        moved = (f"{'BROKEN ' if bad_motion else ''}{spec['motion']}: {fps:.0f}/s, "
                 f"{len(places)} place{'s' if len(places) != 1 else ''}"
                 f"{' at ' + where if where else ''}{swept}")
    slow = frame_time(log)
    cell = lambda items: ", ".join(items[:4]) + (" …" if len(items) > 4 else "") or "none"
    row = (f"{len(words)} | {cell(missing)} | {cell(over)} | {cell(cut)} | {cell(borders)} "
           f"| {ratio:.1f} `{weakest}` | {centers if centers else ''} | {moved} "
           f"| {f'{slow:.1f}' if slow is not None else ''}")
    return row, bool(missing or over or cut or borders or bad_center or bad_motion)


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
    print("| Scene | Theme | Words read | Missing | Overlap | Edge | Doubled borders "
          "| Least contrast | Off center | Motion | Frame p95 ms |")
    print("|---|---|---|---|---|---|---|---|---|---|---|")
    failed = 0
    # One window at a time (a second would cover the first); the reading runs beside it.
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as readers:
        for theme in themes:
            shown, rows = [], []

            def report(wait):
                """Prints the rows that are read, in the order shot: a run that is stopped
                early has told what it saw."""
                nonlocal failed
                while rows and (wait or rows[0][1] is None or rows[0][1].done()):
                    name, reading = rows.pop(0)
                    if reading is None:
                        print(f"| {name} | {theme} | hidden | | | | | | | | |", flush=True)
                        failed += 1
                        continue
                    row, bad = reading.result()
                    failed += bad
                    print(f"| {name} | {theme} | {row} |", flush=True)

            for name, spec in SCENES.items():
                if only and name not in only:
                    continue
                shot = shoot(binary, work, theme, name, spec)
                if shot is None:
                    rows.append((name, None))
                else:
                    shown.append(shot[0][0])
                    rows.append((name, readers.submit(analyse, name, spec, *shot)))
                report(wait=False)
            report(wait=True)
            for at in range(0, len(shown), 12):
                contact_sheet(shown[at:at + 12],
                              work / "audit" / f"sheet-{theme.lower()}-{at // 12 + 1}.png")
    print(f"\nPictures, OCR words and contact sheets: {work / 'audit'}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
