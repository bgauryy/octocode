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
import argparse
import json
import concurrent.futures
import csv
import io
import hashlib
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

def scene(words=(), motion=None, chat=None, sweep=False, lab=None, system=None, absent=(), **smoke):
    """A scene: the run's TINYEDITOR_SMOKE_* variables, the words its picture must show,
    whether it moves ("moving", "still" or None for unchecked), whether a label in it sweeps
    and, for a scene of the chat, the state of the scripted conversation
    (`chat-demo:<state>`)."""
    if chat:
        smoke = dict(smoke, ACTION=";;".join([f"chat-demo:{chat}", *filter(None, [smoke.get("ACTION")])]))
    return {"smoke": smoke, "words": list(words), "motion": motion, "sweep": sweep,
            "config": CHAT_CONFIG if chat or lab else "", "lab": lab, "system": system, "absent": list(absent)}


SCENES = {
    "debugger-live": scene(["VARIABLES", "CALL STACK", "BREAKPOINTS", "answer", "41", "Debug Console"], FILE="main.js", ACTION="debugger-live"),
    "debugger-help": scene(["Debug with confidence", "JavaScript"], ACTION="debugger:help"),
    "debugger-inspect": scene(["BREAKPOINTS", "CALL STACK", "VARIABLES"], ACTION="debugger:inspect"),
    "debugger-output": scene(["Debuggee output", "discarded"], ACTION="debugger:output"),
    "debugger": scene(["Run and Debug", "Configure launch", "BREAKPOINTS", "CALL STACK", "VARIABLES"], ACTION="debugger"),
    "empty": scene(["tinyeditor", "By Octocode", "Go to File", "Show All Commands"]),
    # The design system on one page: every token and shared control.
    "gallery": scene(["Hero", "Title", "background", "accent", "Primary", "Danger", "Selected row",
                      "Word Wrap", "Pop-up"], GALLERY="1"),
    "gallery-end": scene(["Glyphs", "Icons"], GALLERY="1", ACTION="scroll:640,400,60"),
    "gallery-motion": scene(["Preview motion", "Streaming / Thinking"], motion="moving", sweep=True, GALLERY="1", ACTION="scroll:640,400,5"),
    "editor": scene(["lib.rs", "pub fn", "docs"], FILE="src/lib.rs", VIEW="files"),
    "markdown": scene(["Notes", "bold", "Preview"], FILE="docs/notes.md", VIEW="files"),
    "page": scene(["doctype", "Preview", "page.html"], FILE="page.html", VIEW="files"),
    "module": scene(["Read-only", "module", "type", "param"], FILE="plugin.wasm"),
    "diff": scene(["Changes", "Commit", "lib.rs"], SELECT="src/lib.rs", VIEW="scm"),
    "diff-split": scene(["Changes", "lib.rs"], SELECT="src/lib.rs", VIEW="scm", SPLIT="1"),
    "editor-wheel": scene(["lib.rs", "pub fn"], FILE="src/lib.rs", ACTION="scroll:700,300,40"),
    "search-wheel": scene(["wrapping_mul", "lib.rs"], VIEW="search", QUERY="wrapping", ACTION="scroll:150,400,20"),
    "commands-keyboard": scene(["Terminal"], OVERLAY="commands", QUERY="term", ACTION="key:ArrowDown;;key:ArrowUp"),
    "terminal-scrollbar": scene(["Bottom"], TYPE="seq 1 3000\n", ACTION="click:Dismiss notification;;click-at:1099,640"),
    "terminal-wheel": scene(["Bottom"], TYPE="seq 1 3000\n", ACTION="click:Dismiss notification;;scroll:700,650,-40"),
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
    "chat-overview": scene(["Chat history", "Improve chat experience", "Reasoning summary", "Goal", "Reason"], chat="overview:editor"),
    "design-foundations": scene(["Design System", "Type", "Colors"], system="foundations"),
    "design-components": scene(["Design System", "Buttons"], system="components"),
    "design-files": scene(["Design System", "Files"], system="files"),
    "design-search": scene(["Design System", "Search"], system="search"),
    "design-source-control": scene(["Design System", "Source Control"], system="source-control"),
    "design-terminal": scene(["Design System", "Terminal"], system="terminal"),
    "design-problems": scene(["Design System", "Problems"], system="problems"),
    "design-settings": scene(["Design System", "Settings"], system="settings"),
    "design-debugger": scene(["Design System", "Debugger"], system="debugger"),
    "chat-lab-empty": scene(["Design System", "Preview only", "What would you like"], lab="empty"),
    "chat-lab-tools": scene(["Design System", "Run shell", "Goal"], lab="tool-completed"),
    "chat-lab-history": scene(["Design System", "Chat history"], lab="history"),
    "chat-lab-approval": scene(["Design System", "Allow", "Deny"], lab="approval"),
    "chat-lab-flow": scene(["Design System", "14 status tests passed"], lab="empty",
                           ACTION="click:Run sample turn;;click:Start tool;;click:Stream reply;;click:Finish reply"),
    "design-files-open": scene(["Design System", "pub fn status"], system="files",
                               ACTION="click:src/status.rs"),
    "design-search-empty": scene(["No matching results"], system="search",
                                 ACTION="click:Search workspace;;key:cmd+a;;text:absent_symbol"),
    "design-commit-flow": scene(["Committed", "Working tree clean", "Improve status output"],
                                system="source-control",
                                ACTION="click:Stage;;click:Commit message;;text:Improve status output;;click:Commit sample"),
    "design-terminal-flow": scene(["Available sample commands"], system="terminal",
                                  ACTION="click:Clear output;;click:Sample terminal command;;text:help;;click:Run command"),
    "design-problems-flow": scene(["The status formatter takes one argument"], system="problems",
                                  ACTION="click:Errors only;;click:Unexpected argument", absent=["Unused import"]),
    "design-settings-flow": scene(["18", "pub fn status"], system="settings",
                                  ACTION="click:Line numbers;;click:Word wrap"),
    "design-debugger-step": scene(["Paused", "src/status.rs:19"], system="debugger",
                                  ACTION="click:Start debugging;;click:Step over"),
    "design-debugger-stop": scene(["Session ended", "No paused threads"], system="debugger",
                                  ACTION="click:Start debugging;;click:Stop debugging"),
    "design-compact": scene(["Design System", "Chat history"], system="chat:history",
                            ACTION="click:Compact"),
    "design-reduced-motion": scene(["Design System", "Buttons"], system="components",
                                   motion="still", ACTION="click:Reduced motion"),
    "chat-empty": scene(["What would you like to work on", "Summarize this workspace"], chat="empty"),
    # Copy shows under the pointer and usage sits in the meter, so neither is in the picture.
    "chat-done": scene(["serializer", "Send"], motion="still", chat="done"),
    "chat-thinking": scene(["Thinking"], motion="moving", chat="thinking"),
    "chat-tool": scene(["Plan", "Find the commands table"],
                       motion="moving", chat="tool"),
    "chat-streaming": scene(["Responding"], motion="moving", chat="streaming"),
    # OCR does not read the white label of the primary answer ("Allow once") on the accent.
    "chat-ask": scene(["Always allow", "Deny", "Your input is needed", "Reply", "Waiting for approval"],
                      motion="still", chat="ask"),
    "chat-connecting": scene(["Connecting to agent"], motion="moving", chat="connecting"),
    "chat-stopping": scene(["Stopping", "Disconnect", "Awaiting outcome"], motion="moving", chat="stopping"),
    "chat-error": scene(["529", "Send"], chat="error"),
    "chat-swarm": scene(["running", "Docs reader", "research", "req"], motion="moving", chat="swarm"),
    # A settled swarm, opened: done, failed and stopped workers, one with its brief and calls.
    "chat-swarm-done": scene(["failed", "stopped", "Link checker", "Plan"], chat="swarm-done",
                             ACTION="click:acp-call:swarm;;click:swarm-worker:b"),
    "chat-queued": scene(["Queued", "changelog", "Queue"], chat="queued"),
    "chat-stopped": scene(["Stopped", "Copy partial reply"], motion="still", chat="stopped"),
    "chat-auth": scene(["Sign in to the agent to continue"], chat="auth"),
    "chat-draft": scene(["Explain how the flag is parsed"], chat="done",
                        ACTION="click:acp-input;;text:Explain how the flag is parsed;;click-at:1090,445"),
    "chat-sessions": scene(["Chat history", "Recent", "Archived"], chat="done", ACTION="click:Chat history"),
    "chat-unified-sessions": scene(["Sessions", "Review the parser", "Recent", "Update the guide", "Archived"],
                                   chat="sessions", ACTION="click:Sessions"),
    # Open chats as tabs above the conversation, sharing the dock's width (titles cut to
    # fit); a click shows the other chat.
    "chat-tabs": scene(["Update", "Review", "serializer"], chat="tabs"),
    "chat-tabs-switch": scene(["Update the guide", "Review"], chat="tabs",
                              ACTION="click:chat-tab:1", absent=["serializer"]),
    "chat-model-menu": scene(["Claude Haiku 5.5"], chat="done", ACTION="click:Session model"),
    "chat-activity": scene(["Activity", "Run the status"], chat="done", ACTION="click:Activity tab"),
    # The chat as an editor tab: the same conversation at the width of the editor.
    "chat-editor-top": scene(["Reasoning summary", "Plan", "2 tool calls", "Failed", "Denied"],
                             chat="done:editor", ACTION="scroll:640,300,-60"),
    # The reasoning and a tool's request and output, opened: the folded run of finished
    # calls first, then the long output cut to its preview.
    "chat-editor-open": scene(["Request", "Output", "u32", "path", "Show all"], chat="done:editor",
                              ACTION="scroll:640,300,-60;;"
                                     "click:acp-call:read;;click:acp-request:read;;click:acp-output:read"),
    # The end of the reply: a numbered list, a quote, a diagram and a picture.
    "chat-editor-end": scene(["Parse the flag", "The table stays the default", "serializer"],
                             chat="done:editor"),
    "chat-editor-output": scene(["Output", "table_remains_default"], motion="moving", chat="tool-output:editor",
                                ACTION="click:acp-call:shell-live;;scroll:640,500,30;;click:acp-output:shell-live;;scroll:640,500,30"),
    "chat-image-open": scene(["Image preview"], chat="done:editor", ACTION="scroll:640,500,60;;click:Enlarge image preview"),
    "chat-editor-tool": scene(["Plan", "Search workspace"], motion="moving", chat="tool:editor"),
    "chat-editor-ask": scene(["Allow once", "Your input is needed", "Reply", "reason"], chat="ask:editor"),
}


for specimen, expected in {
    "thinking": ["Thinking"],
    "tool-running": ["Run shell command"],
    "queued": ["Queued", "README"],
    "tool-failed": ["Failed"],
    "tool-denied": ["Denied"],
    "question": ["Reply"],
    "streaming": ["Responding"],
    "stopped": ["Stopped"],
    "agent-error": ["529"],
    "system-notices": ["connection", "restored"],
    "finished": ["14 status tests passed"],
    "diff-review": ["Accept", "Reject"],
    "command-picker": ["/compact"],
    "terminal": ["Compiling tiny-app"],
}.items():
    SCENES[f"chat-lab-{specimen}"] = scene(
        ["Design System", *expected], lab=specimen,
        **({"ACTION": "click:Details"} if specimen == "agent-error" else {}))


for panel in ("files", "search", "source-control", "terminal", "problems", "settings", "debugger"):
    SCENES[f"design-{panel}-compact"] = scene(
        ["Design System", panel.replace("-", " ")], system=panel, ACTION="click:Compact")


def fixture(root):
    """A small repository: one commit, then a changed file, an ignored folder and a new file."""
    (root / "src").mkdir(parents=True)
    # A real Rust server may be installed: give it a valid workspace instead of auditing
    # its repeated "failed to discover workspace" notifications over the intended view.
    (root / "Cargo.toml").write_text('[package]\nname = "ui-audit-fixture"\nversion = "0.1.0"\nedition = "2024"\n')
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
    workspace = work / "ws"
    if spec["motion"]:
        # These specimens supply their own chat and gallery data. A language-server
        # install toast from the editor fixture would obscure them and animate independently.
        workspace = work / "motion" / "ws"
        if not workspace.exists():
            workspace.mkdir(parents=True)
            subprocess.run(["git", "init", "-q", str(workspace)], check=True)
    picture = work / "audit" / f"{stem}.png"
    burst = [picture] + [picture.with_suffix(f".f{at}.png") for at in range(1, BURST)]
    pictures = burst if spec["motion"] else [picture]
    # The window lets the pointer through: the mouse of whoever is at the machine neither
    # scrolls nor hovers the picture. The same switch prints the frame times.
    env = dict({key: value for key, value in os.environ.items()
                if not key.startswith(("TINYEDITOR_SMOKE", "TINYEDITOR_DESIGN_SYSTEM", "TINYEDITOR_CHAT_LAB"))},
               TINYEDITOR_HOME=str(home), TINYEDITOR_SMOKE=str(picture),
               TINYEDITOR_TIMING="1", TINYEDITOR_BUDGET_INPUT="isolated")
    if spec.get("system"):
        env["TINYEDITOR_DESIGN_SYSTEM"] = spec["system"]
    if spec.get("lab"):
        env["TINYEDITOR_CHAT_LAB"] = spec["lab"]
    env.update({f"TINYEDITOR_SMOKE_{key}": value for key, value in spec["smoke"].items()})
    if spec["motion"]:
        env.update(TINYEDITOR_SMOKE_MOTION="1", TINYEDITOR_SMOKE_FRAMES=str(BURST))
    written = lambda: all(path.exists() and path.stat().st_size > 0 for path in pictures)
    log_path = work / "audit" / f"{stem}.log"
    for _ in range(TRIES):
        with open(log_path, "w") as log:
            run = subprocess.Popen(
                [binary, "--trust", str(workspace)], env=env, stdout=log, stderr=log, cwd=work
            )
            try:
                deadline = time.monotonic() + (BURST_SECONDS if spec["motion"] else RUN_SECONDS)
                while run.poll() is None and time.monotonic() < deadline:
                    time.sleep(0.2)
            finally:
                if run.poll() is None:
                    run.kill()
                    run.wait()
        if written():
            log_text = log_path.read_text(errors="replace")
            if run.returncode != 0:
                log_text += f"\ntinyeditor: smoke: FAILED process exit {run.returncode}"
            return pictures, log_text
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


def read_words(image, scale=OCR_SCALE, psm=11):
    """The words tesseract reads on the picture: (text, left, top, right, bottom), in pixels."""
    gray = ImageOps.grayscale(image)
    if np.asarray(gray).mean() < 128:
        gray = ImageOps.invert(gray)  # tesseract reads dark text on a light ground better
    zoom = scale * WINDOW_WIDTH / image.width
    # Tight line crops need smooth scaling without Lanczos ringing around thin strokes.
    resample = Image.Resampling.BICUBIC if psm == 7 else Image.Resampling.LANCZOS
    big = gray.resize((round(gray.width * zoom), round(gray.height * zoom)), resample)
    data = io.BytesIO()
    big.save(data, "PNG")
    out = subprocess.run(
        ["tesseract", "stdin", "stdout", "--psm", str(psm), "tsv"],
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


def read_colored_controls(image):
    """OCR colored regions separately so white button text gets local polarity detection."""
    small = image.resize((320, round(image.height * 320 / image.width)))
    rgb = np.asarray(small).astype(np.int16)
    mask = (rgb.max(axis=2) - rgb.min(axis=2) > 80) & (rgb.max(axis=2) > 120)
    seen = np.zeros(mask.shape, dtype=bool)
    words = []
    factor = image.width / small.width
    for y, x in zip(*np.where(mask)):
        if seen[y, x]:
            continue
        todo, points = [(int(y), int(x))], []
        seen[y, x] = True
        while todo:
            row, col = todo.pop()
            points.append((row, col))
            for nr, nc in ((row-1, col), (row+1, col), (row, col-1), (row, col+1)):
                if 0 <= nr < mask.shape[0] and 0 <= nc < mask.shape[1] and mask[nr, nc] and not seen[nr, nc]:
                    seen[nr, nc] = True
                    todo.append((nr, nc))
        ys, xs = zip(*points)
        left, top, right, bottom = min(xs), min(ys), max(xs)+1, max(ys)+1
        if right-left < 8 or bottom-top < 4:
            continue
        box = tuple(round(v * factor) for v in (left, top, right, bottom))
        crop = image.crop(box)
        for text, l, t, r, b in read_words(crop, scale=OCR_SCALE * crop.width / WINDOW_WIDTH):
            words.append((text, l+box[0], t+box[1], r+box[0], b+box[1]))
    return words


def squash(text):
    return "".join(ch for ch in text.lower() if ch.isalnum())


def overlapping_pairs(words):
    """Pairs whose OCR boxes cover a third of the smaller one."""
    for at, first in enumerate(words):
        _, left, top, right, bottom = first
        for second in words[at + 1:]:
            _, ol, ot, other_right, other_bottom = second
            width = min(right, other_right) - max(left, ol)
            height = min(bottom, other_bottom) - max(top, ot)
            smaller = min((right - left) * (bottom - top), (other_right - ol) * (other_bottom - ot))
            if width > 0 and height > 0 and width * height > smaller / 3:
                yield first, second


def overlaps(words):
    return [f"{first[0]}/{second[0]}" for first, second in overlapping_pairs(words)]


def ink_gap(first, second, pixels):
    """Require an actual background column between independently located text and its neighbor."""
    left, right = sorted([first, second], key=lambda word: word[1])
    start, end = max(0, int(np.ceil(left[3]))), min(pixels.shape[1], int(np.floor(right[1])))
    top = max(0, int(np.floor(min(first[2], second[2]))))
    bottom = min(len(pixels), int(np.ceil(max(first[4], second[4]))))
    if start >= end or top >= bottom:
        return False
    gap = pixels[top:bottom, start:end]
    ground = pixels[max(0, top-1), start:end]
    return bool(np.any(np.all(gap == ground, axis=(0, 2))))


def confirmed_overlaps(words, independent, pixels=None):
    """Keep a suspicion unless native-resolution OCR separately locates both words.

    Tesseract sometimes assigns the whole phrase's box to its first token. An independent
    pass must recover both exact tokens at separate positions, or locate one uniquely with
    an actual background column separating it from the other candidate. Otherwise keep it.
    """
    found = []
    for first, second in overlapping_pairs(words):
        left, top = min(first[1], second[1]), min(first[2], second[2])
        right, bottom = max(first[3], second[3]), max(first[4], second[4])
        local = [word for word in independent
                 if left <= (word[1] + word[3]) / 2 <= right
                 and top <= (word[2] + word[4]) / 2 <= bottom]
        one = [word for word in local if word[0] == first[0]]
        two = [word for word in local if word[0] == second[0]]
        separated = len(one) == len(two) == 1 and one[0] != two[0] and not overlaps([one[0], two[0]])
        if not separated and pixels is not None:
            # Strike-through can prevent one word being recognized. A unique exact read of
            # its neighbor plus an ink-free pixel column still proves the boxes are separate.
            separated = ((len(one) == 1 and ink_gap(one[0], second, pixels))
                         or (len(two) == 1 and ink_gap(first, two[0], pixels)))
        if not separated:
            found.append(f"{first[0]}/{second[0]}")
    return found


def read_overlap_regions(image, words):
    """Re-read suspected collisions as local text lines, preserving exact token evidence.

    Sparse-page OCR can attach an entire line to one word. A line segmentation pass must
    independently recover both words at separate positions; otherwise the warning stays.
    """
    found = {}
    for first, second in overlapping_pairs(words):
        left, top = min(first[1], second[1]), min(first[2], second[2])
        right, bottom = max(first[3], second[3]), max(first[4], second[4])
        pad = (bottom - top) / 2
        box = (max(0, int(left-pad)), max(0, int(top-pad)),
               min(image.width, round(right+pad)), min(image.height, round(bottom+pad)))
        crop = image.crop(box)
        found[f"{first[0]}/{second[0]}"] = [
            (text, l+box[0], t+box[1], r+box[0], b+box[1])
            for text, l, t, r, b in read_words(crop, scale=OCR_SCALE * crop.width / WINDOW_WIDTH, psm=7)]
    return found


def read_line_regions(image, words):
    """Recover low-confidence labels using independent full-width text-line reads."""
    bands = []
    for _, _, top, _, bottom in sorted(words, key=lambda word: word[2]):
        if bands and top <= bands[-1][1]:
            bands[-1][1] = max(bands[-1][1], bottom)
        else:
            bands.append([top, bottom])
    found = []
    for top, bottom in bands:
        pad = (bottom-top)/2
        y = max(0, int(top-pad))
        crop = image.crop((0, y, image.width, min(image.height, round(bottom+pad))))
        found.extend((text, l, t+y, r, b+y) for text, l, t, r, b in read_words(crop, psm=7))
    return found


def doubled_borders(pixels, scale):
    """Two hairlines separated by background over 150 points, not one antialiased stroke.

    Adjacent shades alone cannot prove two borders: they also form a single fractional-pixel
    focus ring. Require two distinct strokes and a background gap, with flat ground outside.
    """
    found = []
    for axis, name in ((0, "row"), (1, "column")):
        grid = pixels if axis == 0 else pixels.transpose(1, 0, 2)
        edge = (np.abs(grid[1:].astype(np.int16) - grid[:-1].astype(np.int16)) > 1).any(axis=2)
        for thick in sorted({1, round(scale)}):
            for at in range(1, len(edge) - 3 * thick - 2):
                line = edge[at] & edge[at+thick] & edge[at+2*thick] & edge[at+3*thick]
                line &= (grid[at] == grid[at-1]).all(axis=1)
                line &= (grid[at+3*thick+2] == grid[at+3*thick+1]).all(axis=1)
                ground = grid[at].astype(np.int16)
                line &= (np.abs(grid[at+thick+1].astype(np.int16)-ground) <= 1).all(axis=1)
                line &= (np.abs(grid[at+3*thick+1].astype(np.int16)-ground) <= 1).all(axis=1)
                for between in range(1, thick):
                    line &= ~edge[at+between] & ~edge[at+thick+between] & ~edge[at+2*thick+between]
                run = best = 0
                for on in line:
                    run = run + 1 if on else 0
                    best = max(best, run)
                if best >= 150 * scale:
                    found.append(f"{name} {round((at+1)/scale)}pt")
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
    primary_missing = [word for word in spec["words"] if squash(word) not in read]
    primary_overlap = overlaps(words)
    independent = read_words(image, scale=image.width / WINDOW_WIDTH) if primary_missing or primary_overlap else []
    native_read = squash(" ".join(word[0] for word in independent))
    if independent:
        picture.with_suffix(".native.words.txt").write_text(
            "\n".join(f"{l:.0f},{t:.0f},{r:.0f},{b:.0f}\t{text}" for text, l, t, r, b in independent))
    colored = read_colored_controls(image) if primary_missing else []
    colored_read = squash(" ".join(word[0] for word in colored))
    if colored:
        picture.with_suffix(".controls.words.txt").write_text("\n".join(str(word) for word in colored))
    missing = [word for word in primary_missing if squash(word) not in native_read and squash(word) not in colored_read]
    line_read = ""
    lines = read_line_regions(image, words) if missing else []
    if lines:
        picture.with_suffix(".lines.words.json").write_text(json.dumps(lines, indent=2))
        line_read = squash(" ".join(word[0] for word in lines))
        missing = [word for word in missing if squash(word) not in line_read]
    missing.extend(f"unexpected: {word}" for word in spec.get("absent", [])
                   if squash(word) in read or squash(word) in native_read
                   or squash(word) in colored_read or squash(word) in line_read)
    missing.extend(line for line in log.splitlines() if "tinyeditor: smoke: FAILED" in line)
    over = confirmed_overlaps(words, independent) if independent else primary_overlap
    local = read_overlap_regions(image, words) if over else []
    if local:
        picture.with_suffix(".local.words.json").write_text(json.dumps(local, indent=2))
        over = [flag for flag in over if flag in confirmed_overlaps(words, local.get(flag, []), pixels)]
    picture.with_suffix(".checks.json").write_text(json.dumps({
        "primary_missing": primary_missing, "primary_overlaps": primary_overlap,
        "confirmed_missing": missing, "confirmed_overlaps": over,
        "native_resolution_cross_check": bool(independent), "local_line_cross_check": bool(local), "missing_line_cross_check": bool(lines)}, indent=2))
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
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", nargs="?", help="tinyeditor built with --features scripted")
    parser.add_argument("--list", action="store_true", help="list the named scenes without running")
    parser.add_argument("--scenes", default=os.environ.get("ONLY", ""), help="comma-separated scene names; default all")
    parser.add_argument("--themes", default=os.environ.get("THEMES", ",".join(THEMES)))
    args = parser.parse_args()
    if args.list:
        print("\n".join(SCENES))
        return
    only = [name for name in args.scenes.split(",") if name]
    unknown = set(only) - SCENES.keys()
    if unknown:
        parser.error(f"unknown scenes: {', '.join(sorted(unknown))}")
    themes = [name for name in args.themes.split(",") if name]
    if not themes or set(themes) - set(THEMES):
        parser.error("themes must be Light, Dark, or Light,Dark")
    if not args.binary or not pathlib.Path(args.binary).is_file():
        parser.error("provide an existing scripted tinyeditor binary")
    binary = str(pathlib.Path(args.binary).resolve())
    root = pathlib.Path(os.environ.get("AUDIT_TMP", pathlib.Path(__file__).resolve().parents[2] / ".octocode/tmp/ui-audit"))
    root.mkdir(parents=True, exist_ok=True)
    work = pathlib.Path(tempfile.mkdtemp(prefix="tinyeditor-audit.", dir=root)).resolve()
    (work / "audit").mkdir()
    fixture(work / "ws")
    selected = [name for name in SCENES if not only or name in only]
    digest = hashlib.sha256(pathlib.Path(binary).read_bytes()).hexdigest()
    manifest = {"binary": binary, "sha256": digest,
                "planned": [{"scene": name, "theme": theme} for theme in themes for name in selected],
                "complete": False}
    (work / "audit/run.json").write_text(json.dumps(manifest, indent=2))
    results = []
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
                        results.append({"scene": name, "theme": theme, "passed": False, "details": "capture did not finish"})
                        (work / "audit/report.json").write_text(json.dumps(results, indent=2))
                        continue
                    row, bad = reading.result()
                    failed += bad
                    results.append({"scene": name, "theme": theme, "passed": not bad, "details": row})
                    (work / "audit/report.json").write_text(json.dumps(results, indent=2))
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
    (work / "audit/report.json").write_text(json.dumps(results, indent=2))
    manifest["complete"] = len(results) == len(manifest["planned"])
    manifest["binary_unchanged"] = hashlib.sha256(pathlib.Path(binary).read_bytes()).hexdigest() == digest
    failed += not manifest["binary_unchanged"]
    (work / "audit/run.json").write_text(json.dumps(manifest, indent=2))
    print(f"\nPictures, OCR words and contact sheets: {work / 'audit'}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
