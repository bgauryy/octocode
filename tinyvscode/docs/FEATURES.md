# Features and workflows

Editing, workspaces, Git, search, debugging, terminals, language servers, previews, agent chat, hooks, plugins and settings. See the [workbench layout](WORKBENCH.md) and [keyboard shortcuts](../Keys.md) for navigation. Integration availability and live-test coverage are separate: consult the [feature audit](FEATURE_AUDIT.md) and [debugger validation](DEBUGGER_VALIDATION.md) for tested environments.

## Editor, viewer, and file operations

Syntax coloring covers the built-in languages and languages added by plugins, plus declarative `[[snippet]]` packs. Servers that support semantic tokens add symbol-aware colors; local coloring remains available during startup, errors and edits. Rainbow brackets, indent guides, sticky scope headers, viewport LSP inlay hints, and inline diagnostics are on by default (`bracket_colorization`, `bracket_guides`, `sticky_scroll`, `inlay_hints`, `error_lens`). `Alt+Shift+⏵` and `Alt+Shift+⏴` expand and shrink structural selections across words, paths, strings, brackets, and blocks; `Cmd/Ctrl+Shift+\` jumps to the matching bracket. `Cmd/Ctrl+D` adds the next match. Alt+click adds a cursor. `Alt+Z` wraps lines. `Cmd/Ctrl+\` splits the editor. Linked editing joins an HTML or JSX tag pair.

Tab and Shift+Tab indent the selection in the file's own style: tabs, or 2, 4, or 8 spaces. Enter keeps that indent and opens a level after `{`, `[`, `(`, and `:` in Python. `Cmd/Ctrl+/` toggles a line comment. `Alt+Shift+A` toggles a block comment. Alt+Up and Alt+Down move a line. Alt+Shift+Up and Alt+Shift+Down copy it. `Cmd/Ctrl+Shift+K` deletes it. Brackets and quotes close themselves and wrap a selection (`auto_closing_brackets`). **Format Document** (`Alt+Shift+F`) and **Format Selection** apply the language server's edits as one undo step, and only where those edits were computed.
**Fold** and **Unfold** are `Cmd/Ctrl+Alt+[` and `]`. **Fold All** and **Unfold All** apply to indentation and balanced bracket regions in files up to 2,000 lines and 1 MiB. Language packs can declare custom `brackets` for folds, selection expansion, and bracket navigation. The caret entering a fold opens it. On a clean file in a trusted folder, the status line shows who last changed the caret's line, after the caret rests 300 ms. The editor exposes accessibility information through egui/AccessKit; platform screen-reader interoperability needs separate testing.

A focused button, row, tab, or status item shows a focus ring. `Shift+F10` opens its menu. Dialogs start on the answer, or on Cancel when the answer destroys work. A toast stays while the pointer is on it. `TINYEDITOR_REDUCE_MOTION`, or the OS setting, stops the animations. Lists, the editor, and panels stop at the first and last row.

A file with Git conflict markers shows **Current**, **Incoming**, and **Both**. Each choice is one undo step.

UTF-8 files up to 16 MiB open for editing, including after paste, find and replace, and plugin edits. Above 2,000 lines the editor draws the visible lines. From 16 MiB to 64 MiB, and text that is not UTF-8, open in a read-only viewer. Copy from that viewer stops at 1 MiB. A `.wasm` file lists its sections and instructions, and stops the listing after 8 MiB of text. Other binary files are refused.

Autosave normally writes a temp file and renames it into place (`autosave_ms`, default 1000; `0` saves only when you ask). An outside change asks **Keep mine** or **Reload from disk**. **View: Show File Timeline** joins saves under `~/.tinyeditor/timeline/` with `git log --follow`. New, rename, duplicate, and delete undo with `Cmd/Ctrl+Z`. Deleted files stay in trash for 7 days, up to 1 GiB. **File: Restore Deleted...** brings one back.

Markdown, HTML, and SVG stay as text until you choose **Preview** (`Cmd/Ctrl+Shift+V`). HTML and SVG preview only in a trusted folder. PNG, JPEG, GIF, WebP, ICO, BMP, and PDF use the system web view (WKWebView on macOS, WebView2 on Windows). **Browser: New Tab** opens a short-lived `http` or `https` page.

Each folder in the file tree loads off the UI thread. Ignored files are faded. An empty editor shows the mark and the common commands.

## Workspaces, roots, and profiles

Open a folder, or a `.code-workspace` file with up to 16 roots. **File: Add Folder to Workspace...**, **File: Save Workspace As...**, and **File: Duplicate Workspace** change the roots while the window is open.

`Ctrl+R` (**File: Open Recent…**) switches project in this window and keeps up to 8 evictable workspaces warm; unsaved files and running agents/debuggers pin their workspace. `Cmd/Ctrl+Enter` opens the choice in a new window. **Go: Back** and **Go: Forward** are `Ctrl+−` and `Ctrl+Shift+−` on macOS, and Alt+Left and Alt+Right elsewhere.

Undo is available for buffers up to 1 MiB; larger editable buffers retain incremental edits and saving but do not retain undo history.

A named profile under `~/.tinyeditor/profiles/<name>/` loads only that stack's `[lsp]`, `[tasks]`, and `plugins/`. Five plugins per profile is the useful cap.

An untrusted root blocks Git hooks, `core.fsmonitor`, `gpg.program`, filters, commit, push, pull, automatic shells, tasks, language servers, local web previews, and mutating plugin tools. `--trust` or **Trust This Folder** lifts that.

## Source control and diffs

A single-file Git action uses `--literal-pathspecs`, so a name with `[1]`, `*`, or `?` does not touch a sibling.

Unified or side-by-side diff. `Alt+F5` and `Alt+Shift+F5` step through hunks and files. Stage, unstage, or discard a line, a hunk, or a file.

Commit, amend, or stage everything and commit. Switch or create a branch. Stash and pop. Fetch. Pull with `--ff-only`. Push, with ahead and behind counts. The last 30 commits open as read-only diffs.

## Search and navigation

`Cmd/Ctrl+Shift+F` searches files across every root, using current open-editor contents in place of disk contents. Ignore rules still apply to open files; untitled files and files outside the roots are not included. `Cmd/Ctrl+Shift+H` replaces. Smart case, whole word, and regular expressions are toggles. The search skips `.git`, binaries, symlinks, and `exclude_globs` (`node_modules`, `target`, `.venv`, `dist`, caches) even when the folder has no `.gitignore`.

`Cmd/Ctrl+P` opens a file. `app.rs:120` jumps to line 120. `Cmd/Ctrl+Shift+O` (`@` in Quick Open) jumps to a symbol in the file. `Cmd/Ctrl+T` searches symbols in the workspace before a language server has started.

**Replace All** walks the current search scope afresh; the 5,000-result display limit does not limit replacements. Include/exclude fields and ignore rules apply. Replacement text is literal, including `$1`; regular-expression capture expansion, zero-width replacement, and multiline matching are not supported. Editable UTF-8 files are limited to 16 MiB, including the resulting text. Binary files are skipped and counted; oversized files are refused and reported.

Open source buffers receive one edit and follow normal Save/autosave behavior; undo is available only within the 1 MiB undo limit. Closed files use staged writes with a content check immediately before rename. Changed buffers, changed disk contents, restricted roots, and failed writes are reported rather than overwritten silently. **Cancel Replace All** stops remaining work; completed edits remain. This is a per-file operation, not a workspace-wide transaction, and the content check cannot eliminate an external write racing the final rename.

Search and Problems each have an **Edit … excerpts** button. The virtual list opens source editors as needed. Edit a line and choose **Apply** to create one source-file undo step and LSP delta; **Save** remains in the source tab. If the source changes, **Reload line** refreshes the excerpt before another edit. Undo is disabled above 1 MiB, including excerpt edits.

## Debugging

See the [debugger guide and quality assessment](DEBUGGING.md) for supported operations, tested adapters, and current limits.

In a trusted workspace, open **Run and Debug** from the left activity rail or **Cmd/Ctrl+Shift+D**. JavaScript/TypeScript uses the bundled adapter and needs Node.js on PATH. The active file selects a language default; **Configure launch…** exposes program, attach and adapter settings. Python uses an installed debugpy; Rust uses system LLDB or an explicitly downloaded CodeLLDB. Other language adapters can be registered and downloaded through the opt-in catalog.

Click the source margin or press **F9** to toggle a breakpoint, then **F5** to start or continue. The paused source line is highlighted. Inspect **VARIABLES**, **CALL STACK** and **BREAKPOINTS** in the sidebar; use the icon controls or **F10**, **F11**, **Shift+F11** to step. Recent output appears in the bottom **Debug Console**. The info button provides language and setup tips without covering the source editor.

**Stop** / **Shift+F5** requests termination for launch or detachment for attach and waits for adapter acknowledgement. Changing workspaces parks its debugger session and continues polling it; explicit stop or window shutdown ends the app-owned session. Adapters cannot start in restricted folders. Node child targets share the approved parent endpoint; arbitrary terminal-launch reverse requests remain refused. See the debugger guide for current limitations and live integration coverage.

See [close and resume](WORKBENCH.md#close-and-resume) for draft checkpoints, terminal reconnection, background work and recovery limits.

## Persistent terminals and tasks

Shells run in a detached `tinyeditor --pty-daemon`. Closing the window keeps the process, the scrollback, and the split. Closing the tab sends `SIGHUP`, then `SIGKILL` if the shell stays up. A tab another window already owns shows a disconnect banner and does not stop that shell.

Text on the terminal's own background stays at a 4.5:1 contrast, so a dark-terminal color still reads on a light theme. Cells with a program-set background, and box-drawing or Powerline glyphs, keep the program's colors.

Trackpad scroll is by the pixel. The grid draws true color, bold, italic, underline, strikethrough, CJK, RTL, emoji, and IME. Kitty and iTerm2 images, clickable links, and the Kitty keyboard protocol are on. Find in the terminal is `Cmd/Ctrl+F`.

`Cmd/Ctrl+Shift+B` runs a command from `[tasks]`, `.vscode/tasks.json`, or a detected Cargo, npm, pytest, or Go task. **Testing: Run Tests** (`Cmd+; A`, `Ctrl+; A`) runs tests for the file or the workspace.

## Language servers, themes, and notifications

In a trusted folder, opening a file starts the language server for its language when one is already installed: nothing to click. The editor looks, in order, at your `[lsp]` setting, its own installs under `~/.tinyeditor/servers/`, your `PATH` plus the usual install folders of your OS (Homebrew, MacPorts, Nix, `~/.cargo/bin`, `go/bin`, npm/pnpm/bun/Volta/nvm, uv/pipx, mason, Scoop, WinGet, Chocolatey and more), toolchains (`rustup which`, `xcrun --find` when developer tools are installed), the folder's own `node_modules/.bin`, and last your login shell's `PATH`, for an editor started from the Dock or a desktop launcher. Discovery adds nothing to startup: it runs on a worker when a file opens, lists each folder once and keeps what it learned (`~/.tinyeditor/servers/.discovery/`) so later launches skip the work. A language with no installed server gets an offer to install one. The catalog covers 45 languages. The language item in the status indicator says where the running server came from (for example `gopls (running) · found on PATH`), and `tinyeditor --lsp-health [FOLDER]` prints, for every language, the server a file of it starts and where it was found, or what installing one needs. You get diagnostics, go to definition (`F12`), go to declaration, go to type definition, go to implementation (`Cmd/Ctrl+F12`), references (`Shift+F12`), viewport inlay hints (`inlay_hints`), documentation on the symbol under the pointer, completion (`Ctrl+Space`), signature help, quick fixes (`Cmd/Ctrl+.`), and import updates when you rename a file (`update_imports_on_rename`).

Workspace text edits from rename and quick fixes respect the 16 MiB editor limit. Successful files remain applied when another file fails; the workspace-edit report names each failure. Closed-file writes check the source again before replacing it. File create/rename/delete resource operations in an LSP workspace edit are refused.


Thirteen built-in themes, a live preview in **Preferences: Color Theme**, your own `~/.tinyeditor/themes/*.toml` files, and colors imported from a VS Code theme (`tinyeditor --install`).

The default **Light** and **Dark** themes share one slate palette: a white or slate-900 (`#0F172A`) editor, blue (`#2563EB`) for actions and selection, violet for the agent (`ai`), and emerald, amber and red for success, warning and error. Tool outcomes show as status pills, the agent's reasoning pulses with a blue-to-violet wave, and panels and controls move on the spec's easing curves (panel spring `cubic-bezier(0.16, 1, 0.3, 1)` over 300 ms, control snap `cubic-bezier(0.4, 0, 0.2, 1)` over 150 ms), all standing still under reduced motion.

Up to three toasts sit above the footer, with progress, buttons, **Don't ask again**, and a bell for the ones you missed.

On short windows, the project's language-server setup prompt is available from the notification bell. Opening the Command Palette temporarily hides floating notifications.

Switching Settings sections preserves open form drafts until you return to them. **Reload** discards drafts and reads the saved settings.

## Agent chat, models and connections

Open the agent panel with `Ctrl+Cmd+I` on macOS or `Ctrl+Alt+I` on Windows/Linux. Structured chat can also occupy an editor tab or a second pane. [Coding agents](AGENTS.md) owns setup and detailed workflows; the [README connection table](../README.md#choose-your-connection) compares supported connections.

- **Tiny Agent:** direct OpenAI Chat-compatible, Anthropic Messages and Gemini GenerateContent APIs, saved profiles/models, credential storage and compatible local endpoints.
- **CLI chat:** installed Claude Code, Codex, Cursor, Antigravity and OpenCode adapters, with up to eight independent sessions. Each vendor CLI handles its own login. Choose its allowed actions in **Settings → Providers** (Full access by default).
- **Structured external agents:** ACP v1 commands and the Codex app-server bridge. History, forks, search, models and attachments depend on the connected agent's capabilities. Configured CLI agents can also run in persistent terminals.
- **Pi configuration:** link or import compatible `models.json` definitions. Supported dialects are `openai-completions`, `anthropic-messages` and `google-generative-ai`; unsupported fields/dialects generate compatibility notices. This does not run Pi extensions or import Pi OAuth. See [Pi discovery and import](AGENTS.md#import-pi-models-and-declare-workspace-servers).
- **MCP:** connect stdio and Streamable HTTP servers, select them per profile, and expose workspace tools to external agents with `tinyeditor --mcp`. Workspace declarations support `mcp.json` and `.agent/mcp.json`.

Compose with selections, unsaved buffers, file references, diffs, image/PDF attachments, `@file` references and `/` skills. Queue or edit pending messages, send now, stop/resume work and switch independent chats. The transcript renders streaming Markdown, code, supported diagrams/images, plans, tool details, shell output, usage and elapsed time. Review changed-file cards and diffs or revert agent changes.

Session controls include recent/archived history, search, rename, resume, supported forks and Markdown/JSON export. Tiny Agent supports manual/automatic context compaction, paged tool outputs, prompt caching, budgets, persistent journals and repository memory. Its [tool catalog](../crates/tiny-agent/TINY_AGENT.md#complete-tool-catalog) covers search/edit, LSP, debugging, shell jobs, codemods, plans, questions, skills, MCP and delegation. Advisors, subagents, up to four swarm workers, CoW worktrees and A2A messages/tasks support parallel work.

## Hooks and WebAssembly plugins

[Tiny Agent hooks](AGENT_HOOKS.md) run before or after dispatched model tools, including swarm calls. Configure them per API profile using a workspace Wasm module or an installed plugin asset, optionally filtered by exact tool names. A before-hook can block a call; an after-hook reports checks without rolling back its effects. Pure evaluators have no filesystem/network/WASI imports and use bounded memory and fuel. External CLI, Codex app-server and external ACP agents do not run these hooks; installing a plugin does not enable one.

The [plugin platform](PLUGINS.md) supports signed packages, install/update/disable/uninstall and bisect workflows, capability grants, panels/forms, commands, events, persistent plugin data and agent tools. Declarative packs add languages, snippets, language-server recipes and debugger adapter declarations. Plugins run through the Wasm host API; they are not arbitrary VS Code extensions. See the [create-plugin toolkit](../skills/create-plugin/README.md) to scaffold, validate, sign and package one.

## Command-line and headless operation

The [command-line overview](../README.md#command-line) covers opening workspaces, installing plugins, managing agents and connecting external clients. `tinyeditor --headless [FOLDER]` hosts a workspace without the graphical editor; `--mcp` exposes workspace tools, `--agent-api ID` exposes a saved agent through ACP, and `--agent-mcp ID` exposes agent orchestration through MCP. See [runtime surfaces](../crates/tiny-agent/TINY_AGENT.md#runtime-surfaces-and-cli-modes) for mode ownership and limits.

## `config.toml` settings reference

See [Configure tinyeditor](CONFIGURATION.md) for every top-level setting, defaults and limits, agent profiles, Pi discovery, MCP credentials and grants, plugin settings, and debugger setup.

## Language-server notifications and actions

Server warnings and errors appear in the notification center; server logs stay in its history. Progress updates replace one entry, and cancellable work exposes a Cancel button. Server action requests show the offered buttons and return the selected action or a dismissal.

Opening a server-requested document and applying text edits require an explicit click and a trusted workspace path. Text edits reject stale document versions and use the existing checked-write and undo flow. External URLs and resource create/rename/delete operations are refused. Navigation reveals the requested line; column/range selection is not yet applied. See [LSP validation](LSP_HIGHLIGHT_VALIDATION.md) for executed checks and limits.
