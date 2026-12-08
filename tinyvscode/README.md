# tinyeditor

Open a local folder to edit code, search files, stage individual diff lines and run persistent terminals
in one native window. Coding agents can read the editor's unsaved text through MCP. The executable is
`tinyeditor` and its source lives in `tinyvscode/`.

| What do you want to know? | Where to look |
|---|---|
| What can I do with the editor? | [Run it](#run) · [Features and workflows](#what-it-does) · [Coding agents](#coding-agents-mcp-and-acp) |
| What keeps background work small, and where can it still grow? | [Design choices and their implementation](docs/RESOURCE_DESIGN.md) |
| How did it compare with VS Code on the same machine? | [Measured results, workloads and limits](docs/PERFORMANCE_RUNS.md) |
| How reliable are language servers and plugins? | [Technical review, observed issues and acceptance checks](docs/LSP_PLUGIN_REVIEW.md) |

**Measured footprint.** On one macOS arm64 workspace, tinyeditor and its terminal used 139–143 MiB
of process-tree RSS. VS Code 1.148.0 used 2,134–2,150 MiB with user extensions disabled, or
1,494 MiB with AI features also disabled. The benchmark records the release binary, sampling method
and build status. [December 7 comparison](docs/PERFORMANCE_RUNS.md#idle-workspace)

## Run

```bash
./start.sh                                       # build (if needed) and open current folder
./start.sh --welcome                             # open the Welcome screen
./start.sh --trust /path/to/project              # open and trust a folder or .code-workspace
./start.sh -r /path/to/file.rs                   # open in the active tinyeditor window
./start.sh -d /path/to/project                   # launch detached in the background
```

Or invoke the binary directly after `cargo build --release`:

```bash
target/release/tinyeditor [--trust] [FOLDER]     # default: the current folder
target/release/tinyeditor --welcome              # Welcome screen with Recent & Start cards
target/release/tinyeditor -r [PATH]              # reuse existing window
target/release/tinyeditor --mcp [FOLDER]         # MCP server for a coding agent (see below)
target/release/tinyeditor --pty-daemon           # background PTY host keeping shells alive across restarts
target/release/tinyeditor --plugin <subcommand>  # list | install | uninstall | keygen | sign | check
target/release/tinyeditor --sandbox <subcommand> # create [--name ID] | list | remove <ID>
```

Needs Rust 1.95 or newer and `git` on the `PATH`.

## What it does

| Area | Features |
|---|---|
| Source Control | Staged Changes and Changes with status letters and counts; stage, unstage and discard per file or all at once; commit, amend; "stage all and commit" when nothing is staged; the last 30 commits, each opening as a read-only diff; sections fold |
| Diff | Unified or side by side; stage, unstage or discard a hunk, or click lines and apply only those; F7 and Shift+F7 step through hunks and then files |
| Git | Switch or create a branch, fetch, pull (fast-forward only), push, ahead/behind counts, stash and pop |
| Terminals | Any number of shells in tabs, each in a PTY: 256 and true color, bold/italic/underline/strikethrough, Unicode scripts (Hebrew, Arabic, CJK, Cyrillic, Devanagari, Thai), color emojis, IME composition, pixel-exact box-drawing/block/Braille/Powerline glyphs, inline images (Kitty `ESC _ G` direct `t=d` and iTerm2 `OSC 1337`), `OSC 8` clickable links, scrollback, mouse selection, bracketed paste, `?1004` focus events, Kitty keyboard disambiguation, full-screen programs, and Shift-drag mouse override. Tabs show the active foreground process or `OSC 0/2` title (double-click or run “Terminal: Rename Terminal…” to pin a custom name; clear to restore automatic naming), ask before killing a running process on close, and survive window restarts via `--pty-daemon` plus `state.redb` scrollback snapshots. |
| Search | As you type, across the folder, with ripgrep's engine built in (nothing to install): its ignore rules (`.gitignore` in a repository, `.ignore`, `.rgignore`), hidden files included, `.git`, binary files and symbolic links skipped. Smart case, whole word, regular expression; the match is highlighted. Results stream in grouped by file and open at their line; the first 5,000 are kept. Quick open lists git's files inside a repository, so tracked files that match an ignore rule stay reachable, and walks the folder with the same rules elsewhere. |
| Editor | Syntax colors for about 30 file types (comments, strings, numbers, keywords); a bar that resolves merge conflicts one click at a time (current, incoming or both); Markdown preview |
| Files | File tree with an icon per kind of file and quick open (both fine with tens of thousands of entries, also outside git); a plain text editor up to 512 KiB that follows the file on disk; a read-only viewer up to 64 MiB for larger and non-UTF-8 files with line-range selection and bounded `Cmd/Ctrl+C` copy |
| Web tabs | Images, SVG, PDF and HTML files open as previews, and "Browser: New Tab" opens a web page, in the system's own web view (macOS and Windows) |
| Tasks | Command lines from the settings, run from the command palette in a terminal tab of their own |
| Themes | Dark, light, 13 bundled palettes, your own, or any VS Code color theme file; a picker previews them live |
| Plugins | Chrome-Extension-style WebAssembly plugins (`manifest_version = 1`, plus legacy `api = 2..4`): Ed25519-signed packages (`plugin.sig`), explicit permission & `host_permissions` consent, Extension Manager (`Cmd/Ctrl+Shift+X`) and `--plugin` CLI (`https://github.com/bgauryy/tiny-editor/plugins`, `github:owner/repo`, local folders, `.tinyplugin` archives), activity-rail/side/right/bottom `ViewNode` panels, clickable status-bar items, CSP-locked HTML forms, conflict-safe shortcuts, editor edits/diagnostics, outbound `net.fetch`, and `plugin__<id>__<tool>` MCP tools |
| Sessions | A folder reopens with its tabs, terminals, view and panel sizes |
| Notifications | Toasts above the status bar with buttons and progress (at most three at once, the rest wait); errors and questions stay until dismissed; a bell in the status bar counts the unread ones and opens the history |
| Coding agents | `Cmd/Ctrl+L` (“Agent: Open”) starts or focuses `[agent] command` — in a terminal tab wired to `TINYEDITOR_SOCKET` (`protocol = "terminal"`) or in a native right-hand Agent Client Protocol v1 panel (`protocol = "acp"`, streamed Markdown, clickable tool calls, sessions, permission prompts, and non-PTY `terminal/*` execution via `ExecGovernor`) — alongside an **Activity** view with per-client changeset **Revert** and soft path leases. `tinyeditor --mcp` serves `read`, `search`, `edit`, `write`, `context`, `diagnostics`, `lsp`, `open`, `notify`, and enabled `plugin__<id>__<tool>` tools across both active and warm background workspaces. |

A dot marks a changed file whose change did not come from this window (a command in a terminal, a coding agent,
another program) until you open its diff.

A background thread re-reads the working tree while the window has focus: every `refresh_min_secs`, or less often
on a repository where one read is slow (the pause is 20 times the read, up to 15 seconds), and at once when the
window regains focus. The window redraws only when the result differs.

Edits are saved by themselves, and an open file follows the file on disk; see [Saving and undo](#saving-and-undo).

### Coding agents (MCP and ACP)

Press `Cmd/Ctrl+L` (“Agent: Open”) to open or focus `[agent] command` (default `claude`):
- With `protocol = "terminal"` (default), the agent starts in a PTY tab with `TINYEDITOR_SOCKET` set and opens the right-hand **Activity** view listing every `MCP` tool call; clicking a row opens its file or diff.
- With `protocol = "acp"`, the agent speaks the Agent Client Protocol v1 (`initialize`, `session/new`, `session/list`, `session/load`, `session/prompt`, `session/cancel`, `fs/read_text_file`, `fs/write_text_file`, `terminal/create`, `terminal/output`, `terminal/wait_for_exit`, `terminal/kill`, `terminal/release`, `session/request_permission`) to a native right-hand **Agent** panel with streamed Markdown, clickable tool calls, session resume, non-PTY build-slot execution (`ExecGovernor`), and inline permission buttons, while also wiring `tinyeditor --mcp` in `mcpServers`.

Add `tinyeditor --mcp` to any agent as a stdio MCP server, started in the project folder (for example
`claude mcp add tinyeditor -- tinyeditor --mcp`). It answers the handshake and the tool list itself and sends each
tool call to the window open on that folder, through a socket in `~/.tinyeditor/run/` (mode 0700); with no window
the call says which folder to open. Terminals of the window set `TINYEDITOR_SOCKET`, so an agent started there
reaches it from any folder. `[agent] mcp = false` closes the socket.

| Tool | What it does |
|---|---|
| `read` | A file as the editor holds it, unsaved text included, paged by line, with an 8-byte hex `revision` token |
| `search` | Single-folder or multi-root search with ripgrep's engine, honoring `exclude_globs`; open tabs with unsaved edits are searched as the editor holds them |
| `edit` | Replaces exact occurrences through the editor or serialized disk lock, verifying optional `expectedRevision` and recording Timeline + changeset snapshots |
| `write` | Creates or replaces a file inside the workspace (refusing to clobber dirty user tabs without matching `expectedRevision`) |
| `context` | Workspace root(s), open tabs, the active tab, the selected git change, enabled agent plugins, and restricted mode |
| `diagnostics` | Live `tiny-lsp` diagnostics (`error` / `warning` / `info` / `hint`) already held by the window, without spawning a duplicate compiler |
| `lsp` | Read-only `symbols` (fast workspace/file index), `definition`, and `hover` routed through the window's live language servers |
| `open` | Shows a file as text, or its diff, without taking the keyboard: in a background tab while you type |
| `notify` | Asks you with a notification and returns the button you chose |

None runs a program. A call the window does not take within 3 seconds fails without changing anything (a read
then comes from the disk).

## Trust

A folder you have not trusted opens in **restricted mode**. You can read files, changes and diffs, and stage or
unstage. Nothing the folder configures is run:

- git is told not to run the folder's file-system monitor (`core.fsmonitor`, which `git status` would start),
  its hooks, or its signature-checking program (`gpg.program`, which `git log` would start), and not to use its
  text converters;
- a folder whose git configuration (the repository's or the worktree's) defines content filters is not read at
  all, because git has no switch to skip
  a filter;
- commit, fetch, pull and push are off (they run hooks, signing programs, credential helpers, remote commands);
- no shell starts until you ask for one, and tasks and plugin-requested commands do not run;
- search and quick open outside a repository read the folder inside the app and start no program.

"Trust this folder" in the side bar, `--trust` on the command line, or "Trust This Folder" in the command palette
lifts this for the folder; "Trust everything in <parent>" covers its sibling folders too.

## Keys

`tinyeditor --keys` prints this list. Every command is also in the command palette, with its shortcut beside it.

| Key | Action |
|---|---|
| Cmd/Ctrl+Shift+P | Show all commands |
| Cmd/Ctrl+P | Go to file. Several words narrow the list; `app.rs:120` opens at line 120. |
| Cmd/Ctrl+T | Go to symbol in workspace (`fn`, `struct`, `class`, `interface`, `def`, `#` headings) |
| Cmd/Ctrl+Alt+P | Switch project or `.code-workspace` in this window (`Cmd/Ctrl+Enter` opens in a new window) |
| Cmd/Ctrl+D | Select word at caret, or add the next matching occurrence for simultaneous editing |
| Cmd/Ctrl+N | New file in the open folder |
| Cmd/Ctrl+Shift+N | Open a new `tinyeditor` window |
| Cmd/Ctrl+O | Open a file, folder or `.code-workspace` |
| Cmd/Ctrl+Alt+O | Open a folder in this window |
| Cmd/Ctrl+Shift+F | Search in files |
| Cmd/Ctrl+Shift+H | Replace in files |
| Cmd/Ctrl+F | Find in the active editor (or in the terminal while focused) |
| Cmd/Ctrl+Alt+F | Find and replace in the active editor |
| Cmd/Ctrl+Shift+O | Go to symbol in the active editor (`@` in Quick Open) |
| Ctrl+G | Go to `:line` or `:line:column` in the active editor |
| Cmd/Ctrl+Shift+B | Run task (`[tasks]`, `.vscode/tasks.json`, or auto-detected Cargo/npm/pytest/Go CLI tasks) |
| Cmd/Ctrl+Shift+T | Run active file or workspace tests in the integrated terminal |
| Cmd/Ctrl+Shift+V | Preview the Markdown, HTML or SVG file being edited (auto-reloads on save) |
| Cmd/Ctrl+S | Save now |
| Cmd/Ctrl+Shift+S | Save active file as a new path |
| Cmd/Ctrl+Alt+S | Save all open files |
| Cmd/Ctrl+Z | Undo in the editor; in the Files view, undo the last file operation |
| Cmd/Ctrl+Shift+Z | Redo in the editor (Cmd/Ctrl+Y too) |
| Cmd/Ctrl+W | Close tab |
| Cmd/Ctrl+Shift+W | Close window |
| Ctrl+Tab | Next tab |
| Ctrl+Shift+Tab | Previous tab |
| Cmd/Ctrl+Alt+⏴ | Go back (across files and switched workspaces) |
| Cmd/Ctrl+Alt+⏵ | Go forward |
| F2 | Rename the file or folder selected in the Files view (while it has the keyboard) |
| F7 | Next change |
| Shift+F7 | Previous change |
| F12 | Go to the definition of the symbol at the text cursor (needs a language server) |
| Shift+F12 | Find all references to the symbol at the text cursor |
| Cmd/Ctrl+. | Show quick fixes and code actions from the language server |
| Alt+Z | Toggle soft word wrap in the editor |
| Cmd/Ctrl+Alt+\ | Split the active editor side by side |
| Ctrl+Space | Show the language server's suggestions at the text cursor; Up/Down choose, Enter or Tab accept, Escape closes |
| Cmd/Ctrl+Enter | Commit (in the message box) |
| Ctrl+Shift+G | Show Source Control |
| Cmd/Ctrl+Shift+E | Show Files |
| Cmd/Ctrl+Shift+X | Show Plugins |
| Cmd/Ctrl+L | Open or focus the coding agent (`[agent] command`: terminal tab + Activity view, or ACP panel) |
| Cmd/Ctrl+B | Show or hide the side bar |
| Ctrl+` | Focus or hide the terminal |
| Ctrl+Shift+` | New terminal |
| Cmd/Ctrl+\ | Split the active terminal side by side |
| Cmd/Ctrl+1 … 9 | Switch to that terminal |
| Cmd/Ctrl+, | Open the settings file |
| Cmd/Ctrl+= | Larger text |
| Cmd/Ctrl+− | Smaller text |
| Cmd/Ctrl+0 | Back to the settings' text size |

Choosing the view that is already on show hides the side bar. Outside macOS, Ctrl+P, Ctrl+S, Ctrl+W, Ctrl+B and
Ctrl+, go to the shell while a terminal has focus.

## Home folder

Everything the app keeps is in `~/.tinyeditor` (or the folder `TINYEDITOR_HOME` names):

| Path | Holds |
|---|---|
| `config.toml` | Your settings. Saving the file applies it. |
| `themes/` | `*.toml` themes and VS Code `*-color-theme.json` files |
| `plugins/` | `<id>/plugin.toml` + `plugin.wasm` + optional `plugin.sig`, `icon.png`, forms, and `.agent-tools.json` |
| `profiles/<name>/` | Isolated stack profile (`config.toml` `[lsp]`/`[tasks]`, `plugins/`) keeping unrelated tooling unloaded |
| `timeline/` | Bounded per-file local save snapshots unified with `git log --follow` in `View: Show File Timeline` |
| `state.redb` | Trusted folders, sessions, the picked theme and text size, chosen language servers, "Don't ask again" answers, `PLUGIN_GRANTS` consent & TOFU signer records, global/workspace `PLUGIN_KV` storage |
| `servers/` | Language servers installed from an offer |
| `run/` | The sockets of open windows, for `tinyeditor --mcp` (mode 0700) |
| `trash/` | Deleted files and folders, a week at most, for Undo and “File: Restore Deleted…” |

Several windows share the store; each is its own process.

```toml
theme = "Dark"            # Dark, Light, or a theme in themes/. Unset: follow the system.
font_size = 13            # Terminal, diff and editor text, in points (8 to 32).
shell = "/bin/zsh"        # Unset: your login shell.
scrollback = 10000        # Lines each terminal keeps.
refresh_min_secs = 2      # Shortest pause between two reads of the working tree.
autosave_ms = 1000        # Save edits this long after the last keystroke. 0: only Cmd/Ctrl+S saves.

[tasks]                   # Offered in the command palette as "Task: <name>".
test = "cargo test"

[lsp]                     # A language server per file extension, started when such a file opens.
rs = "rust-analyzer"
py = "pyright-langserver --stdio"

[agent]                   # Coding agents.
mcp = true                # Serve the window's MCP socket for `tinyeditor --mcp`; false: none.
command = "claude"        # The agent Cmd+L starts.
protocol = "terminal"     # terminal: it runs in a terminal tab; acp: it talks to a panel.

[plugins]                 # Plugin registry, disabled list, trusted Ed25519 keys, per-plugin settings.
registry_url = "https://raw.githubusercontent.com/bgauryy/tiny-editor/main/plugins/index.toml"
disabled = []
trusted_keys = []

[keys]                    # User shortcut overrides (always win over plugin [[keybinding]]).
# "radar.scan" = "alt+shift+r"
```

With a server set, the status bar counts its errors and warnings (click for the list, or run "Problems: Show
Errors and Warnings"), and F12 goes to a definition. A server runs the project's code, so none starts in a
restricted folder.

Without an `[lsp]` entry, a trusted folder gets an offer: when it opens, one notification names the servers for
its main languages (Use, Install, Choose…, Not now), and a file of another language gets its own, with "Don't ask
again". A server you choose is kept in the state store and applies only where `[lsp]` has no entry, which always
wins. Offered servers install into `~/.tinyeditor/servers/`, with progress in the notification and the output in a
tab. A command may quote a word (`"/path with space/server" --stdio`).

A key this version does not know is ignored with a notice. A file that does not parse leaves the previous
settings in effect and the notice gives the line and column.

| Variable | Effect |
|---|---|
| `TINYEDITOR_HOME` | The home folder |
| `TINYEDITOR_THEME` | Theme name; wins over `config.toml` |
| `TINYEDITOR_PLUGINS` | Plugin folder; wins over `plugins/` in the home folder |
| `TINYEDITOR_TIMING` | Print startup timings and frame counts to stderr |

## Themes

A theme sets the window, diff and terminal colors. Your own is a TOML file in `themes/`:

```toml
name = "Mine"
background = "#101010"    # editor area; also decides dark or light unless `dark` says so
panel = "#0b0b0b"         # side bar, terminal, status bar
text = "#dddddd"
weak_text = "#808080"
accent = "#ff8800"
border = "#222222"
added = "#2ea043"
removed = "#f85149"
modified = "#d29922"

[terminal]                # foreground, background, black … white, bright_black … bright_white
red = "#ff5555"
```

Thirteen themes are built in: Catppuccin Latte and Mocha, Dark 2017 (the Visual Studio look), Dracula, GitHub Dark and Light, Gruvbox Dark, Monokai,
Nord, One Dark, Solarized Dark and Light, and Tokyo Night ([sources and licenses](crates/tiny-app/themes/README.md)).
"Preferences: Color Theme" in the command palette lists every theme; moving through the list previews each one,
Enter keeps it, Escape or a click outside the list goes back. The picked theme is remembered in the state store and wins over `config.toml`
until you pick "Follow the settings file".

A VS Code color theme works as it is: put its JSON file in `themes/`, or take it out of an extension with

```bash
tinyeditor --install path/to/extension-folder-or.vsix
```

which copies the extension's color themes and prints the name to put in `theme = "…"`. Only the `colors` map is
used (35 of its keys have a counterpart here); `tokenColors` are not, because the editor does not highlight
syntax. Nothing in the extension is run.

## Design

Every size in the UI comes from [`crates/tiny-app/src/look/design/`](crates/tiny-app/src/look/design/mod.rs): a 4-point grid,
22-point rows and status bar and a 48-point icon rail (the sizes in VS Code's source), one corner radius, three
text sizes. Every color comes from the theme. A new view uses those tokens and the shared row and heading styles, so
it looks like the rest.

## Editing

Code is colored by a small built-in tokenizer: a language is a row of data (comment markers, quotes, keywords),
not a grammar, so four kinds of token are told apart and nothing more. Colors come from the theme's terminal
palette, so every theme has them. Files up to 512 KiB are edited; larger ones open read-only with the same
colors.

A file with conflict markers shows a bar above the text: the number of conflicts and three buttons that resolve
the first one with the current side, the incoming side or both, then move to the next. Save and stage as usual.

"Markdown: Open Preview" (Cmd/Ctrl+Shift+V) shows the Markdown file being edited as a page in a tab beside it,
in the theme's colors, and refreshes it when the file is saved. Raw HTML in the file is shown as text, links keep
only web and in-page targets, and the page forbids scripts, so previewing a file from anywhere is safe.

## Saving and undo

Edits are saved without asking: one second (`autosave_ms`) after the last keystroke, and at once when you switch
to another tab, click out of the text, switch to another program, run a file operation (rename, duplicate,
delete), close the tab or close the window. Cmd/Ctrl+S saves at once. The dot on a tab means edits that are
not on disk yet: a save is waiting for the pause, or it failed.

A save writes a new file beside the old one and puts it in its place, keeping its permissions, so a crash
halfway leaves the old file whole. A file that is a link is written where the link points; a file with other
hard links, or owned by another user, is written in place so they stay intact. A read-only file is not
written.

Nothing is written over a change made on disk by something else (a terminal, a coding agent, another
editor). An open file without unsaved edits takes such a change at once. One with unsaved edits keeps them,
stops saving and shows a bar: "Keep mine" saves your edits over the file, "Reload from disk" takes the file
(Undo brings your edits back). A save that fails (a read-only file, a full disk) shows a bar with the reason
and "Try again"; the edits stay in the tab. A file deleted on disk keeps its text in its tab, whose name is dimmed
and struck through; saving after a pause stops, and only Cmd/Ctrl+S or "Save to recreate" in its bar writes
it again. Closing a tab or the window, or quitting (Cmd+Q, Quit in the
Dock), asks only for such files. With
`autosave_ms = 0` nothing is saved until Cmd/Ctrl+S, and closing asks about every file with unsaved edits.

A file with conflict markers is saved like any other: the markers were already on disk, and each conflict
resolved with the bar is one step of undo. The merge is finished only when you stage the file. Files over
512 KiB open read-only and are never written.

Each open file has its own undo history, kept while its tab is open and when it closes and opens again with
the same text. Typing is undone a word at a time; a paste, a conflict resolved with the bar, a plugin's
replacement and a reload from disk are a step each. The history holds up to 4 MiB of changed text per file
and is never written to disk (it holds text you deleted). Cmd/Ctrl+Z undoes in the editor even after you
clicked elsewhere; a text box with the keyboard (the commit message, search, a prompt) and the terminal keep
the keys for themselves.

File operations can be undone too. Cmd/Ctrl+Z in the Files view, or “File: Undo File Operation”, takes back the
newest new file, new folder, rename, duplicate or delete of this window, and the one before on the next press.
It does nothing that could lose work, and says why: a new file or a copy is removed only while it is as it was
made, a new folder only while empty, and a rename or a delete goes back only to a name that is still free. Open
tabs follow a rename back.

Delete moves the item into `trash/` in the home folder (renamed there, or copied and then removed from another
disk) and asks nothing, unless an open tab of it has edits that could not be saved. The trash outlives the
window: “File: Restore Deleted…” lists what was deleted in this folder and puts the chosen item back.
Items stay a week, and the trash keeps at most 1 GiB, oldest out first; it is cleaned when the app starts. It is
the app's own folder, not the system's Trash, so Undo works the same on every system. A file git tracks can also
be brought back with git.

## Menus

Right-click opens a menu in the file tree, the editor text, the editor tabs, the Source Control rows (changes,
section headers, commits), the search results, the diff lines, the terminal and its tabs, and the rows of plugin
views. Every menu groups its entries in the same order, with a line between the groups: open, new, clipboard, copy
as (path, relative path, `path:line`, name, hash, line), find, change (stage, unstage, discard), modify (rename,
duplicate, delete), window (reveal, open in the default app or a terminal, close), and what plugins add, last.
An entry that does not apply is left out; one that cannot run now is greyed out and its tooltip says why.

| Where | What it adds |
|---|---|
| Files | New File…, New Folder…, Rename…, Duplicate, Delete, Copy Path, Reveal in Finder, Open in Terminal |
| Editor text | Cut, Copy, Paste, Select All, Copy Path with Line (`src/app.rs:120`, as quick open takes it), Find in Files for the selection |
| Editor tabs | Close, Close Others, Close to the Right, Close All, Reveal in Files View |
| Diff lines | Stage, unstage or discard the hunk or the selected lines, Open File at that line |
| Terminal | Copy, Paste, Select All, Clear, New Terminal; on a tab: Rename, Close, Close Others |

"New File…" takes `folder/name` and makes the folders. A file operation stays inside the open folder: it does
not follow a symbolic link, does not touch `.git` and never overwrites a file, also not one whose name differs
only in case on a disk that ignores case. Open tabs follow a rename and keep their unsaved text. Delete moves the
item into the app's trash, so it can be undone (see [Saving and undo](#saving-and-undo)); deleting a file with
edits that could not be saved asks first. File operations work in restricted mode, as saving does.

In the Files view a click selects a row (and opens a file or folds a folder); the selection follows the file
on show. A double-click on a row, or F2 while the view has the keyboard, renames it with the same prompt as
"Rename…"; Escape cancels.

A right-click inside the editor's selection keeps it. In the terminal, a program that asked for the mouse gets
the right button too; hold Shift for the menu.

The file entries are also commands of the palette, for the file of the tab on show: “File: New File…”,
“File: New Folder…”, “File: Open Workspace from File…”, “File: Add Folder to Workspace…”,
“File: Save Workspace As…”, “File: Duplicate Workspace”, “File: Toggle Auto Save”, “File: Revert File”,
“File: Close Folder”, “File: Rename…”, “File: Duplicate”, “File: Delete”, “File: Copy Path”,
“File: Copy Relative Path”, “File: Reveal in Finder”, and “View: Close Other Tabs” and “View: Close All Tabs”.

## Web tabs

The app has no browser engine and no image or PDF decoder. A web tab embeds the web view the system already has
(WKWebView on macOS, WebView2 on Windows) as a child of the window; on Linux there is none and these files open
as text.

- A file ending in `png`, `jpg`, `jpeg`, `gif`, `webp`, `bmp`, `ico`, `svg`, `pdf`, `html` or `htm` opens as a
  preview. "Open as text" in its bar shows the source instead; "Open in default app" hands it to the system.
- "Browser: New Tab" opens a page: type an address and press Enter. Only `http` and `https` load. The tab is a
  private session: no cookies or history are kept between runs.
- In restricted mode the folder's files do not preview, because a page, an SVG or a PDF can carry scripts.
- The web view is a native child window, so it hides while a dialog or the command palette is open, and keys
  typed while it has focus go to the page, not to the app's shortcuts.

## Plugins

Full developer reference: [`docs/PLUGINS.md`](docs/PLUGINS.md). Standalone Zod v4 validator, keygen, signer, and
packager skill for agents and authors: [`skills/create-plugin/`](skills/create-plugin/SKILL.md).

A plugin is a self-contained folder (`plugin.toml`, optional `plugin.wasm`, optional Ed25519 `plugin.sig`, optional
`icon.png` and HTML forms) running in a fuel-metered, 64 MiB wasmi sandbox on its own bounded worker thread.
Manifest parsing is lightweight and zero-Wasm before Frame 1; plugins activate lazily on their declared
`[[trigger]]` (`startup`, `command`, `view`, `language`, `file_glob`, `agent_tool`).

### `manifest_version = 1`

```toml
manifest_version = 1
id = "radar"
name = "Workspace Radar"
version = "1.0.0"
description = "Actionable TODO/FIXME radar with panel widgets, status item, form, and MCP tool"
icon = "📡"
form = "pages/settings.html"   # rendered with strict CSP; submits via tinyplugin://submit
permissions = ["read:workspace", "diagnostics", "storage", "ui", "events", "agent"]
# host_permissions = ["https://api.github.com/*"]   # required with "net:http"

[[trigger]]
kind = "startup"

[[command]]
id = "radar.scan"
title = "Radar: Scan Workspace Markers"

[[keybinding]]
command = "radar.scan"
key = "Cmd/Ctrl+Alt+R"    # never shadows [keys] user overrides or built-in shortcuts
when = "editor"

[[view]]
id = "radar.panel"
title = "Marker Radar"
placement = "right"       # "side" | "right" | "bottom" | "rail" (max 1 rail icon per plugin)

[[status]]
id = "radar.status"
title = "Radar"
align = "right"           # "left" | "right"
priority = 40
click = { kind = "toggle_view", view = "radar.panel" }

[[on]]
event = "file:saved"      # coalesced & discrete workspace/editor/git/UI events

[[agent.tool]]
name = "scan_markers"     # exposed over `tinyeditor --mcp` as `plugin__radar__scan_markers`
description = "Scan workspace files for TODO/FIXME markers"
read_only = true
input_schema = { type = "object", properties = {} }
```

### Managing & Signing Plugins (`--plugin` CLI and Extension Manager)

Open the Extension Manager with `Cmd/Ctrl+Shift+X`, or use the headless CLI. The install command accepts a catalog ID, a `github:owner/repo[@ref]` reference, a local plugin directory, or a `.tinyplugin` archive.

```bash
tinyeditor --plugin list
tinyeditor --plugin install ./examples/plugin-radar
tinyeditor --plugin install --dev ./my-plugin     # symlink for live rebuild + Reload
tinyeditor --plugin uninstall [--purge-data] <id>
tinyeditor --plugin keygen ./keys                 # Ed25519 keypair (ed25519:<base64>)
tinyeditor --plugin sign ./my-plugin ./keys/plugin.key
tinyeditor --plugin check ./my-plugin             # verifies manifest + PACKAGE_SIG_V1 digests
```

Official catalog: [`https://github.com/bgauryy/tiny-editor/plugins`](https://github.com/bgauryy/tiny-editor/tree/main/plugins).
Installing or upgrading a plugin records explicit consent (`permissions`, `host_permissions`, and TOFU `signer_pubkey`)
in `PLUGIN_GRANTS`; any new permission, widened host pattern, or signer key change pauses activation until re-approved.

### Permissions (`manifest_version = 1` and legacy `api = 2..4`)

| Permission | Lets the plugin |
|---|---|
| `read:workspace` | Read confined workspace files, file lists, and git status/diffs (never `.git` or symlink escapes) |
| `read:editor` | Read active editor buffer, cursor, selection, and buffer revision |
| `write:selection` | Replace the current selection as a single undo step |
| `write:editor` | Apply revision-checked range edits (`editor.apply_edit`) and open files at lines |
| `diagnostics` | Publish/clear plugin diagnostics merged alongside LSP diagnostics |
| `storage` | Persist up to 1 MiB per `(plugin, scope)` (`global` and `workspace` scopes) |
| `net:http` | Make `net.fetch` calls strictly matching `host_permissions` (blocks loopback/RFC1918/metadata SSRF, re-validates redirects, disabled in restricted workspaces when holding `read:workspace`) |
| `ui` | Render `ViewNode` widgets, status badges, notifications (`notify`), and CSP-locked HTML forms |
| `events` | Subscribe to `[[on]]` workspace, editor, and git lifecycle events |
| `agent` | Expose `plugin__<id>__<tool>` MCP tools and `[agent.context]` summaries |
| `terminal` | Propose a shell command; the user inspects and approves each run (blocked in restricted mode) |

### Example Plugins

- [`examples/plugin-radar`](examples/plugin-radar) (`manifest_version = 1`, Ed25519-signed, ~49 KB `.wasm`): activity-rail & right-panel `ViewNode` dashboard, clickable status badge, CSP-locked HTML settings form, revision/workspace scanner, diagnostics, and `plugin__radar__scan_markers` MCP tool.
- [`examples/plugin-panel`](examples/plugin-panel) (`api = 4`, ~18 KB `.wasm`): right-panel view, interactive Approve/Reject notification, and declarative `.review` syntax highlighting.
- [`examples/plugin-todo`](examples/plugin-todo) (`api = 3`, ~37 KB `.wasm`): TODO report command, side view, status item, and editor right-click menu.
- [`examples/plugin-summary`](examples/plugin-summary) (`api = 3`, ~21 KB `.wasm`): zero-permission diff summary command and menu item.

Legacy `api = 2..4` manifests (including zero-Wasm `[[language]]` and `[[server]]` data plugins) continue to load
unchanged through automatic manifest normalization. VS Code extensions do not run here; their color themes install
with `tinyeditor --install`.

## Layout

| Crate | Role |
|---|---|
| [`crates/tiny-git`](crates/tiny-git) | Runs the `git` command line: status, diffs, patches for part of a hunk, restricted mode. No UI. |
| [`crates/tiny-config`](crates/tiny-config) | The home folder: settings file and the state store (redb). No UI. |
| [`crates/tiny-search`](crates/tiny-search) | Text search and file listing on ripgrep's library crates, in the process: streaming, limits, cancellation. No UI. `grep-regex` (the matcher: literal or regex, smart case, whole word), `grep-searcher` (line-by-line reading, binary detection, UTF-16 with a byte-order mark), `grep-matcher` (where on a line the match is) and `ignore` (the parallel walk with ripgrep's ignore rules) are the crates ripgrep itself is built from; no PCRE2 and no SIMD switches. |
| [`crates/tiny-lsp`](crates/tiny-lsp) | Language-server client, catalog and installer: diagnostics, go to definition, hover, completion (`completionItem/resolve`) and signature help. No UI. |
| [`crates/tiny-notify`](crates/tiny-notify) | Notifications: replace by key, expiry, queue, history, "Don't ask again". No UI, no dependency. |
| [`crates/tiny-agent`](crates/tiny-agent) | Coding-agent bridge: the MCP server (seven built-in tools + plugin tools, paging, stdio proxy, window sockets), the ACP v1 stdio client, and the bounded Activity log. No UI. |
| [`crates/tiny-plugin`](crates/tiny-plugin) | WebAssembly plugin host on wasmi: `manifest_version = 1` & legacy `api = 2..4`, Ed25519 `PACKAGE_SIG_V1` signing, `host_permissions` & `net.fetch`, multi-source package installer, `ViewNode` trees. No UI. |
| [`crates/tiny-app`](crates/tiny-app) | The `tinyeditor` binary: egui window, terminals on `alacritty_terminal`, themes, background work. |

## Not there yet

Language-server symbol rename and code actions, a debugger, a three-way merge editor, a
history graph, semantic highlighting, selecting text in the read-only viewer, and web tabs
on Linux. Staging, unstaging or discarding single lines of
a newly added or a deleted file is refused by git (use the whole file). The code type-checks for Linux
(`x86_64-unknown-linux-gnu`) and Windows (`x86_64-pc-windows-msvc`) but has never been run there.
