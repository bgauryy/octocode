# Workbench

The window is a rail, a sidebar, the editor, a right panel, and a bottom panel. A plugin uses the same slots.

```text
┌──────────────────┐ ┌────────────────┐ ┌────────────────────┐ ┌────────────────┐
│ RAIL             │ │ SIDE           │ │ EDITOR             │ │ RIGHT          │
│ Files            │ │ file tree      │ │ tabs and code      │ │ Tiny Agent/CLI │
│ Search           │ │ search         │ │ split diff         │ │ Activity       │
│ Source Control   │ │ changes        │ │ diagnostics        │ │                │
│ Run and Debug    │ │ debugger       │ │ paused source      │ │                │
│ Plugins          │ │ plugins        │ │                    │ │ plugin panel   │
│ plugin icon      │ │                │ │ plugin panel       │ │                │
│ Settings         │ │                │ │                    │ │                │
└──────────────────┘ └────────────────┘ └────────────────────┘ └────────────────┘
┌───────────────────────────────────────────────────────────────────────────────┐
│ Terminal · Problems · Debug Console                                           │
└───────────────────────────────────────────────────────────────────────────────┘
```

The rail opens one sidebar view. `Cmd+Shift+E` Files, `Cmd+Shift+F` Search, `Ctrl+Shift+G` Source Control, `Cmd+Shift+X` Plugins, `Cmd+Shift+D` Run and Debug. Agent is `Ctrl+Cmd+I` (`Ctrl+Alt+I` on Windows and Linux). Terminal is `Ctrl` and backtick. On Windows and Linux, Command is Control.

The top-right speech bubble or `Cmd+L` (`Ctrl+L` on Windows and Linux) opens external CLI chat. The right panel's **Tiny Agent | CLI** switch selects the harness; switching leaves sessions on the other side running. CLI chat discovers installed executables and supports up to eight independent sessions. Tiny Agent uses saved API/ACP/Codex profiles. See [Coding agents](AGENTS.md) for the different send shortcuts, permissions and session controls.

[Configuration](CONFIGURATION.md) · [Keyboard shortcuts](../Keys.md) · [Features](FEATURES.md) · [Back to README](../README.md)

## Work in several workspaces

Use **File: Open Recent…** (`Ctrl+R`) to switch within a window. Hidden workspaces continue polling terminal output, CLI turns, ACP connections and their debugger. Running agents/debuggers and unsaved files keep a workspace resident; the eight-workspace cache limit applies to evictable slots. Plugin workers follow the visible workspace, so hidden plugin-tool calls still require activation.

## Close and resume

**Close workspace** shows unsaved-file and runtime status, with these choices:

| Choice | Result |
|---|---|
| Keep running | Show Welcome while retaining the workspace in the background. |
| Close and resume later | Save a checkpoint, then release an idle workspace. Running agents/debuggers keep it in the background. |
| Stop and close | Save a checkpoint, then stop workspace services and shells. |
| Cancel | Leave the workspace open. |

A failed checkpoint keeps the workspace available. Reopen it from Recent to restore supported file/web/diff tabs, editor drafts, caret/selection/scroll, split settings and terminal references. Draft recovery does not write source files. If the saved disk timestamp or length changed, normal saving reports a conflict. This metadata check cannot detect a change that preserves both timestamp and length.

When quitting with unsaved edits, **Keep for later** checkpoints drafts without saving source files. Closing the window stops app-owned agents and debuggers; daemon terminals can remain alive. A process that already ended cannot be resumed. A terminal whose saved process cannot be attached displays previous output and offers **Start shell**; restoring output never automatically replays a command. CLI conversation references and composer drafts are restored, and interrupted turns require an explicit new message.

Checkpoints run periodically and on explicit close. A crash can lose edits made since the last successful checkpoint. Undo history and arbitrary transient tabs are not fully restored. Different multi-root workspace identities have separate terminal lists; old ambiguous primary-folder terminal lists are not automatically assigned to a multi-root workspace. If another window publishes different saved state first, a stale checkpoint is refused rather than overwriting it.

## Shared spacing and notifications

The footer uses a 22-point control row inside 4-point top/bottom and 8-point side insets. Notifications anchor to the window's bottom-right above that footer, including when the AI panel is open or the window resizes. Their width contracts with the viewport. Deleted Source Control filenames have a horizontal strike centered on the visible letters, excluding the activity marker and folder.

Spacing, typography, colors, motion and reusable controls belong to `tiny-ui::design`; see the [design system](DESIGN_SYSTEM.md) before adding view-specific styling.

## Scrolling and list navigation

Scrollbars remain visible when a view has more content and reserve space beside its text. The terminal scrollbar supports track clicks and dragging through history. Up/Down move through results without wrapping at the ends; the same behavior applies to file lists, pickers and completions. Keyboard selection stays visible with a small scroll adjustment instead of jumping to the center. Query inputs retain Home/End for moving their caret.
