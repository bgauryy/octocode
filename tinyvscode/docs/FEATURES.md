# Features and workflows

User reference for editing, workspaces, Git, search, terminals, language servers, previews, and `config.toml` settings in `tinyeditor`.

## Editor, viewer, and file operations

- **Smart editing aids:** Table-driven syntax coloring (~30 built-in languages plus declarative plugin languages), rainbow `bracket_colorization`, indent `bracket_guides`, `sticky_scroll` scope headers, inline `error_lens` diagnostics, HTML/JSX `linked_editing`, multi-cursor selection (`Cmd/Ctrl+D`), soft word wrap (`Alt+Z`), and side-by-side editor splits (`Cmd/Ctrl+Alt+\`).
- **Editing operations (`editor/edit_ops/`):** Tab and Shift+Tab indent and outdent the selected lines in the file's detected style (tabs or `2`/`4`/`8` spaces); Enter keeps the line's indentation and opens a level after `{`, `[`, `(` (and `:` in Python); `Cmd/Ctrl+/` and `Alt+Shift+A` toggle line and block comments; `Alt+⏶/⏷` move, `Alt+Shift+⏶/⏷` copy and `Cmd/Ctrl+Shift+K` delete lines; brackets and quotes close themselves and wrap a selection (`auto_closing_brackets`); **Format Document** (`Alt+Shift+F`) and **Format Selection** apply the language server's edits as one undo step, and only to the text they were computed for. Each operation is one undo step in files of any editable size.
- **Folding, blame, cursors and screen readers:** **Fold** / **Unfold** (`Cmd/Ctrl+Alt+[` / `]`), **Fold All** and **Unfold All** fold indentation regions in files up to `2,000` lines (the caret entering a fold opens it); the status footer shows who last changed the caret's line and when (`git blame`, clean files in trusted folders, after the caret rests `300 ms`); Alt+click adds a cursor; and screen readers (VoiceOver, NVDA, Orca) read the editor through `accesskit`.
- **Keyboard and motion:** focused buttons, rows, tabs and status items show a focus ring; `Shift+F10` opens the focused item's context menu; Source Control and Search lists keep the arrow keys after a click and scroll the cursor into view; dialogs start on their answer, or on Cancel when the answer destroys work (drawn in the error color); a toast stays while the pointer is on it; reduced motion (`TINYEDITOR_REDUCE_MOTION` or the OS setting) also stops egui's own animations and the progress spinner; and every list, editor and panel stops at its first and last row, with no rubber-band overscroll on a trackpad.
- **Merge conflict controls:** Files containing Git conflict markers display one-click **Current**, **Incoming**, and **Both** actions above the buffer; each click records a single undo step.
- **Large-file viewer:** UTF-8 files up to `16 MiB` open as editable tabs (enforced on open and across paste, Find/Replace, and plugin edits; above `2,000` lines through a viewport-windowed widget); files from `16 MiB` to `64 MiB` (and text that is not UTF-8) open in a read-only virtualized viewer with line-range selection and `1 MiB`-bounded copy. A `.wasm` module opens there as its interface (imports, exports, custom sections; function bodies are not listed); other binary files are refused.
- **Safe saving, Timeline, and Trash:** Autosave stages atomic writes (`autosave_ms = 1000`; `0` for manual save only) and pauses on external disk edits (**Keep mine** vs **Reload from disk**). **View: Show File Timeline** unifies local save snapshots (`~/.tinyeditor/timeline/`) with `git log --follow`. File tree operations (`New`, `Rename`, `Duplicate`, `Delete`) undo with `Cmd/Ctrl+Z`, and deleted items stay recoverable for `7` days (`<= 1 GiB`) with **File: Restore Deleted...**.
- **Web and media previews (`WebTab`):** Markdown, HTML, and SVG open as text with a **Preview** button above the editor; the button, `Cmd/Ctrl+Shift+V`, or **Open Preview** in the tab's menu shows the rendered page beside the text (Markdown theme-styled and script-free; HTML and SVG in trusted folders only); opening `.png`, `.jpg`, `.gif`, `.webp`, `.ico`, `.bmp`, or `.pdf` renders natively through `WKWebView` (macOS) or `WebView2` (Windows), and **Browser: New Tab** opens an ephemeral `http`/`https` session.
- **Files view and the empty editor:** Expanding any root or subfolder reads directory entries on a background worker (`Msg::FolderChildrenLoaded`) so slow volumes never stall frames. Files and folders hidden by `.gitignore`, `.ignore`, `.rgignore`, or global Git excludes render faded. An empty editor area displays the app mark and common commands.

## Workspaces, roots, and profiles

- **Single-folder and multi-root (`.code-workspace`):** Open a folder or a JSONC `.code-workspace` file (up to `16` roots). Use **File: Add Folder to Workspace...**, **File: Save Workspace As...**, and **File: Duplicate Workspace** to manage roots live.
- **Fast project switching:** `Ctrl+R` (**File: Open Recent…**) switches workspaces in the current window while keeping up to `8` recent workspaces warm in memory (`Cmd/Ctrl+Enter` opens in a new window). **Go: Back** and **Go: Forward** (`Ctrl+−` / `Ctrl+Shift+−` on macOS, `Alt+Left` / `Alt+Right` elsewhere) jump back and forward across files and workspaces.
- **Stack profiles:** Bind a workspace to a named profile under `~/.tinyeditor/profiles/<name>/` to load only that stack's `[lsp]`, `[tasks]`, and `plugins/` (recommended cap: `5` plugins per profile).
- **Restricted mode:** Untrusted roots disable Git hooks, `core.fsmonitor`, `gpg.program`, filters, commit/push/pull, automatic shells, tasks, language servers, local web previews, and mutating plugin tools until trusted (`--trust` or **Trust This Folder**).

## Source Control and diffs

- **Literal-path safety:** Every single-file Git operation (`diff`, `stage`, `unstage`, `discard`, `file_log`, `show_file_diff`) passes `--literal-pathspecs`, so filenames containing `[1]`, `*`, or `?` never affect sibling files.
- **Line, hunk, and multi-file review:** Inspect unified or side-by-side diffs, step across hunks and files with `Alt+F5` / `Alt+Shift+F5`, and stage, unstage, or discard individual selected lines, whole hunks, or entire files.
- **Repository actions:** Commit, amend, "stage all and commit", switch or create branches, stash and pop, fetch, fast-forward pull (`--ff-only`), push with ahead/behind counts, and inspect the last `30` commits as read-only diffs.

## Search and navigation

- **In-process `ripgrep` search (`Cmd/Ctrl+Shift+F` / `Cmd/Ctrl+Shift+H`):** Streams matches across all workspace roots and unsaved open buffers with smart case, whole-word, and regular-expression toggles; skips `.git`, binaries, symlinks, and `exclude_globs` (`node_modules`, `target`, `.venv`, `dist`, caches) even without `.gitignore`.
- **Quick Open and symbols:** `Cmd/Ctrl+P` opens files (`app.rs:120` jumps to line `120`), `Cmd/Ctrl+Shift+O` (`@` in Quick Open) jumps to document symbols, and `Cmd/Ctrl+T` searches symbols across the workspace even before a language server starts.

## Persistent terminals and tasks

- **Crash- and restart-proof shells:** Terminals run inside a detached `tinyeditor --pty-daemon` session (`setsid`) and snapshot scrollback into `state.redb`, preserving running processes and split layouts when the window closes and reopens. Explicit tab close escalates `SIGHUP` to `SIGKILL` if a shell ignores hangup, while a tab whose session is attached by another window shows a disconnect banner and closes without terminating the new owner's shell.
- **Rich rendering:** Smooth sub-line pixel trackpad scrolling, true color, bold/italic/underline/strikethrough, CJK/RTL/emoji/IME input, pixel-aligned box-drawing/Braille/Powerline glyphs, Kitty and iTerm2 inline images, `OSC 8` clickable links, Kitty keyboard protocol, and terminal find (`Cmd/Ctrl+F`).
- **Tasks and test runner:** `Cmd/Ctrl+Shift+B` runs commands from `[tasks]`, `.vscode/tasks.json`, or auto-detected Cargo/npm/pytest/Go tasks; **Testing: Run Tests** (`Cmd+; A`, `Ctrl+; A`) runs tests for the active file or workspace.

## Language servers, themes, and notifications

- **Language servers (`tiny-lsp`):** Automatic server detection and one-click installation into `~/.tinyeditor/servers/`; provides diagnostics, go to definition (`F12`), references (`Shift+F12`), hold-pointer docs, completion (`Ctrl+Space`), signature help, quick fixes (`Cmd/Ctrl+.`), and import updates on file rename (`update_imports_on_rename`).
- **Themes:** Thirteen built-in palettes, live preview in **Preferences: Color Theme**, custom `~/.tinyeditor/themes/*.toml` palettes, and VS Code theme import (`tinyeditor --install <ext-or.vsix>`).
- **Notifications:** Up to three concurrent toasts above the footer with progress indicators, action buttons, **"Don't ask again"** persistence, and unread bell history.

On short windows, the project's language-server setup prompt is available from the notification bell. Opening the Command Palette temporarily hides floating notifications.

Switching Settings sections preserves open form drafts until you return to them. **Reload** discards drafts and reads the saved settings.

## `config.toml` settings reference

Edit `~/.tinyeditor/config.toml` (`Cmd/Ctrl+,`); saving applies changes immediately.

| Key / Table | Default | Effect |
|---|---|---|
| `theme` · `font_size` · `menu_bar` | system · `13.0` · `"auto"` | Color theme name, UI/editor/terminal text size (`8..=32`), and top menu mode (`"auto"`, `"top"`, `"compact"`, `"off"`). |
| `shell` · `scrollback` | login shell · `10000` | Terminal shell executable and retained scrollback lines per tab. |
| `autosave_ms` · `refresh_min_secs` | `1000` · `2` | Autosave delay (`0` = manual only) and minimum Git working-tree poll interval. |
| `startup_welcome` | `true` | Show the Welcome screen when launched without a target path. |
| `bracket_colorization` · `bracket_guides` · `linked_editing` · `sticky_scroll` · `auto_closing_brackets` | `true` | Editor visual and structural editing aids; `auto_closing_brackets` closes brackets and the language's quotes as you type. |
| `error_lens` · `error_lens_max_problems` | `true` · `25` | Inline end-of-line diagnostic text and per-file cap (`1..=200`). |
| `update_imports_on_rename` | `true` | Request LSP `workspace/willRenameFiles` edits when renaming files. |
| `workspace_warm_lsp` · `workspace_lsp_idle_secs` · `lsp_max_rss_mb` | `2` · `600` · `4096` | Warm parked LSP slot cap (`0..=8`), idle stop timeout (`>= 30 s`), and per-server RSS ceiling (`256..=65536 MiB`). |
| `exclude_globs` | 16 build/cache globs | Glob patterns excluded from search, Quick Open, and indexing. |
| `[tasks]` · `[lsp]` · `[keys]` | `{}` | Named shell tasks, extension-to-server overrides, and shortcut overrides: a command title as the palette shows it (`"Edit: Toggle Line Comment" = "ctrl+shift+7"`, two presses as `"cmd+k cmd+s"`, `"none"` unbinds) or `"<plugin_id>.<command>"`. A user shortcut takes its chord from the command that had it; unknown names, unreadable chords and clashes are listed when the settings apply. **Preferences: Open Keyboard Shortcuts** lists every command and writes this table for you: click a command and press its new keys. |
| `[agent]` · `[mcp.servers.<name>]` · `[plugins]` | enabled | Coding-agent mode/build slots, external MCP servers, and plugin catalog/settings (see [Coding agents](AGENTS.md) and [Plugins](PLUGINS.md)). |
