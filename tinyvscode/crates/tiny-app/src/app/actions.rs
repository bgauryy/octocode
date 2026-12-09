//! What the user asks for during a frame ([`Action`]), and the palette's commands on the tab on show.

use std::path::PathBuf;

use tiny_core::git::{Change, SyncVerb};

use crate::scm::diff::DiffAction;
use crate::scm::panel::Group;
use crate::shell::menu::PluginCall;
use crate::shell::overlay::{NameFor, OverlayKind};

use super::Selected;
use super::msg::Clip;
use super::tabs::SideView;
use super::terminals::TerminalDo;

/// Active view inside the bottom panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BottomView {
    #[default]
    Terminal,
    Problems,
}

/// A command of the palette that acts on the tab on show and its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnActive {
    /// In the file's folder, or in the open folder with no file on show.
    NewFile,
    NewFolder,
    Rename,
    Duplicate,
    Delete,
    CopyPath,
    CopyRelativePath,
    Reveal,
    CloseOtherTabs,
}

/// Something the user asked for during this frame, carried out after the UI is drawn.
#[derive(Debug, Clone)]
pub enum Action {
    Select(Selected),
    Stage(Vec<PathBuf>),
    Unstage(Vec<PathBuf>),
    StageAll,
    UnstageAll,
    /// Ask before throwing work away.
    ConfirmDiscard(Vec<Change>),
    Discard(Vec<Change>),
    Patch(DiffAction),
    Commit,
    Sync(SyncVerb),
    /// Put every change on the stash.
    Stash,
    /// Bring back the newest stash.
    PopStash,
    Checkout(String),
    CreateBranch(String),
    OpenFile(PathBuf),
    /// Open a file and show the given line (1-based).
    OpenFileAt(PathBuf, u32),
    /// Go to where the symbol at the text cursor is defined, as the language server says.
    GoToDefinition,
    /// Start the language server of the file on show again (also after it failed).
    RestartLanguageServer,
    /// Show the language server's suggestions at the text cursor.
    TriggerSuggest,
    /// List the errors and warnings the language servers report.
    ShowProblems,
    /// Show what a commit changed.
    ShowCommit {
        hash: String,
        subject: String,
    },
    /// Show the Markdown, HTML or SVG file being edited as a rendered page.
    PreviewMarkdown,
    /// The same for the open file at this path (its Preview button, its tab's menu).
    PreviewFile(PathBuf),
    /// Open a file as text even when it has a preview.
    OpenAsText(PathBuf),
    /// Open a browser tab at this address; empty waits for one to be typed.
    OpenBrowser(String),
    OpenSettings,
    OpenSettingsToml,
    /// Open Settings on its Keyboard Shortcuts page.
    OpenKeyboardShortcuts,
    ProfileSettings(String),
    ConnectSavedProfile {
        id: String,
        revision: String,
        login: bool,
    },
    /// Save the file in the tab on show.
    Save,
    /// Take back the newest change of the text on show.
    Undo,
    /// Do the change undone last again.
    Redo,
    /// The user's choice in the bar of an editor whose edits could not be saved.
    OnDisk(PathBuf, crate::editor::view::OnDisk),
    /// Take back the newest file operation (new file, rename, duplicate, delete).
    UndoFileOperation,
    /// Bring back this item of the trash (`File: Restore Deleted…`).
    RestoreDeleted(crate::editor::undo::Trashed),
    /// Close the tab on show.
    CloseTab,
    /// The next (or previous) tab.
    CycleTab(bool),
    /// Show the Search view with the keyboard in its box.
    FocusSearch,
    /// Make the code text one step larger or smaller; zero goes back to the settings' size.
    Zoom(i8),
    RunPlugin {
        plugin: usize,
        command: String,
        title: String,
    },
    /// Run a `[tasks]` entry of the settings in a new terminal.
    RunTask(String),
    /// The next (or previous) hunk, then the next changed file.
    NextChange(bool),
    /// Search the files for the text in the search box.
    Search,
    /// Fold or unfold a section of the Source Control list.
    ToggleGroup(Group),
    CopyText(String),
    Open(OverlayKind),
    ShowView(SideView),
    NewTerminal,
    SplitTerminal,
    RenameTerminal,
    /// Closes the terminal on show.
    CloseTerminal,
    ToggleTerminal,
    ToggleMaximizeTerminal,
    ToggleTerminalList,
    ToggleSidebar,
    Refresh,
    /// Trust this folder (or a parent of it) from now on.
    Trust(PathBuf),
    /// Use this theme from now on; `None` leaves the theme as it was before a preview.
    ChooseTheme(Option<String>),
    /// Ask for the name of a new file in this folder.
    NewFile(PathBuf),
    /// Ask for the name of a new folder in this folder.
    NewFolder(PathBuf),
    /// Ask for a new name for this file or folder.
    Rename(PathBuf),
    /// The name a prompt asked for was typed: create or rename.
    Named(NameFor, String),
    /// Copy this file beside itself.
    Duplicate(PathBuf),
    /// Delete this file or folder, asking first when that cannot be undone or would lose
    /// unsaved edits.
    ConfirmDelete(PathBuf),
    Delete(PathBuf),
    /// A file command of the palette, for the file of the tab on show.
    OnActive(OnActive),
    /// Show this file or folder in the system's file manager.
    Reveal(PathBuf),
    /// Show this file in the Files view.
    RevealInTree(PathBuf),
    /// Hand this file to the system's default app for it.
    OpenExternally(PathBuf),
    /// Start a shell in this folder.
    OpenInTerminal(PathBuf),
    /// Close this tab.
    CloseTabAt(usize),
    /// Close every tab but this one.
    CloseOtherTabs(usize),
    /// Close the tabs after this one.
    CloseTabsToRight(usize),
    CloseAllTabs,
    /// Search the files for this text.
    SearchFor(String),
    /// Cut, copy, paste or select all in the editor on show.
    Clipboard(Clip),
    Terminal(TerminalDo),
    /// Ask before discarding a hunk or lines.
    ConfirmPatch(DiffAction),
    /// Run the command of a plugin's menu entry on what the menu was opened on.
    RunPluginItem {
        plugin: usize,
        command: String,
        title: String,
        call: PluginCall,
    },
    /// Send a structured UI event (`ui:view-action`) to a plugin's background worker.
    PluginUiEvent {
        plugin_id: String,
        event: String,
        payload: serde_json::Value,
    },
    /// Focus/toggle a plugin view in its panel or activity rail.
    PluginShowView {
        plugin_id: String,
        view_id: String,
    },
    /// Open a plugin's CSP-locked local HTML settings form.
    PluginOpenForm {
        plugin_id: String,
        form: Option<String>,
    },
    /// Enable, approve, or disable an installed plugin.
    PluginSetEnabled {
        plugin_id: String,
        enabled: bool,
    },
    /// Reload an installed plugin from disk.
    PluginReload(String),
    /// Uninstall an installed plugin (optionally purging `PLUGIN_KV` data).
    PluginUninstall {
        plugin_id: String,
        purge_data: bool,
    },
    /// Install a plugin from a registry id, `github:owner/repo`, archive, or local path.
    PluginInstall {
        source: String,
        dev_link: bool,
    },
    /// Open or focus the configured coding agent (`Agent: Open`).
    OpenAgent,
    OpenChatEditor,
    AttachEditorContext,
    MoveChatToPanel,
    /// Show or hide the right-hand Agent & Activity panel.
    ToggleAgentPanel,
    /// Switch this window in place to `WorkspaceSpec` (`Active` -> `Warm`).
    SwitchWorkspace(tiny_core::config::WorkspaceSpec),
    /// Open `WorkspaceSpec` in a separate native OS window.
    OpenWorkspaceNewWindow(tiny_core::config::WorkspaceSpec),
    /// Spawn a new empty `tinyeditor --welcome` window.
    NewWindow,
    /// Close the active folder/workspace back to `Tab::Welcome`.
    CloseWorkspace,
    /// Request closing the window.
    CloseWindow,
    /// Prompt to open a file, folder, or `.code-workspace`.
    PromptOpenFileOrFolder,
    /// Prompt to open a folder.
    PromptOpenFolder,
    /// Prompt to open a `.code-workspace` file.
    PromptOpenWorkspaceFile,
    /// Prompt to add another root folder to the current workspace.
    PromptAddFolderToWorkspace,
    /// Prompt to save the active editor buffer to a new path.
    PromptSaveAs,
    /// Prompt to save the current workspace as a `.code-workspace` file.
    PromptSaveWorkspaceAs,
    /// Remove a root folder from a multi-root workspace.
    RemoveFolderFromWorkspace(PathBuf),
    /// Duplicate the active workspace in a new window.
    DuplicateWorkspace,
    /// Apply a path chosen from `OverlayKind::OpenPath` or the native OS dialog.
    PickedPath {
        purpose: super::workspace::PathPurpose,
        path: PathBuf,
    },
    /// Pin or unpin an item in `RECENT`.
    SetRecentPinned {
        key: String,
        pinned: bool,
    },
    /// Remove one entry from `RECENT`.
    RemoveRecent(String),
    /// Clear all unpinned entries from `RECENT`.
    ClearRecent,
    /// Save all open dirty tabs immediately.
    SaveAll,
    /// Toggle `autosave_ms` between `1000` and `0`.
    ToggleAutoSave,
    /// Revert the active editor tab from disk.
    RevertFile,
    /// Open or focus `Tab::Welcome`.
    OpenWelcome,
    /// Step backward in cross-workspace `JumpHistory`.
    JumpBack,
    /// Step forward in cross-workspace `JumpHistory`.
    JumpForward,
    /// Stop LSP servers of a parked warm workspace.
    StopParkedLsp(String),
    /// Terminate shells of a parked warm workspace.
    KillParkedShells(String),
    /// Evict and stop a parked warm workspace completely.
    CloseParkedWorkspace(String),
    /// `Cmd+D` (`Selection: Add Next Occurrence`): select word or add next match for multi-cursor edit.
    AddNextOccurrence,
    /// An editing operation on the focused editor's selected lines (comment, indent, move, copy,
    /// delete).
    Edit(crate::editor::edit_ops::Op),
    /// Format the focused editor's file (`selection`: only the selected lines) through its
    /// language server.
    Format {
        selection: bool,
    },
    /// Fold or unfold the focused editor's code.
    Fold(FoldOp),
    /// Run a resolved task command directly in the integrated terminal.
    RunTaskCommand {
        name: String,
        command: String,
    },
    /// `Cmd+Shift+T` (`Testing: Run Tests`): run the active file or workspace test command.
    RunTests,
    /// Open a File Timeline entry (Git commit diff or local save snapshot diff).
    OpenTimelineEntry {
        path: PathBuf,
        entry: crate::editor::timeline::TimelineEntry,
    },
    /// Switch the window to an isolated stack profile (`<base_home>/profiles/<name>`).
    SwitchProfile(String),
    /// Open/refresh the live `Process Explorer` tab.
    OpenProcessExplorer,
    /// Begin interactive `O(log2 N)` Extension Bisect across enabled plugins.
    StartPluginBisect,
    /// Record one Extension Bisect observation (`bad = true` if issue reproduced).
    BisectStep {
        bad: bool,
    },
    /// Cancel Extension Bisect and restore original enabled plugins.
    StopPluginBisect,
    /// Toggle Sticky Scroll (`sticky_scroll`).
    ToggleStickyScroll,
    /// Toggle Capped Inline Error Lens (`error_lens`).
    ToggleErrorLens,
    /// Toggle Bracket Pair Colorization & Active Guides (`bracket_colorization` / `bracket_guides`).
    ToggleBracketColorization,
    /// Toggle Linked HTML/JSX Tag Editing (`linked_editing`).
    ToggleLinkedEditing,
    /// Open in-buffer Find (`replace = false`) or Find & Replace (`replace = true`).
    EditorFind {
        replace: bool,
    },
    /// Open the sidebar Search & Replace view focused on Replace.
    FocusReplaceInFiles,
    /// Apply workspace-wide Replace All across matched files and open buffers.
    ReplaceInFiles,
    /// Jump to 1-based `(line, column)` in the active editor tab.
    GotoLineCol {
        line: u32,
        column: u32,
    },
    /// Toggle or focus the 2-pane side-by-side editor split (`Cmd/Ctrl+Alt+\`).
    SplitEditor,
    /// Toggle soft word wrap in the editor (`Alt+Z`).
    ToggleWordWrap,
    /// `Shift+F12`: Find all LSP references to the symbol at the cursor.
    FindReferences,
    /// Rename the symbol at the cursor across workspace files via LSP `textDocument/rename`.
    RenameSymbol,
    /// `Cmd/Ctrl+.`: Request LSP code actions / quick fixes at the cursor.
    QuickFix,
    /// Apply a workspace-confined LSP `WorkspaceEdit` across open tabs and disk.
    ApplyWorkspaceEdit(tiny_core::lsp::WorkspaceEdit),
    /// Move a file or folder inside the workspace via Drag-and-Drop.
    MoveEntry {
        from: PathBuf,
        dest_dir: PathBuf,
    },
    /// Copy a file or folder inside the workspace via modifier Drag-and-Drop (`Option`/`Ctrl`).
    CopyEntry {
        from: PathBuf,
        dest_dir: PathBuf,
    },
    /// Import external OS files/folders into a target directory inside the workspace.
    ImportExternal {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
    },
    /// Open or add OS-dropped folders/files to the workspace, expanding and showing folders.
    AddDroppedFolders(Vec<PathBuf>),
    /// Open a file directly in the side-by-side right split pane.
    OpenInSplit(PathBuf),
    /// Reorder an editor tab from `from` to `to`.
    ReorderTab {
        from: usize,
        to: usize,
    },
    /// Reorder a workspace root folder in multi-root Explorer from `from` to `to`.
    ReorderWorkspaceRoot {
        from: usize,
        to: usize,
    },
    /// Paste shell-escaped file/folder paths into a terminal pane (`target_terminal` or active).
    PastePathsInTerminal {
        paths: Vec<PathBuf>,
        target_terminal: Option<usize>,
    },
}

/// What a fold command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldOp {
    Fold,
    Unfold,
    FoldAll,
    UnfoldAll,
}
