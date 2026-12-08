//! Full command catalog (`COMMANDS`): keyboard-first navigation, native replacements,
//! stack profiles, tasks/tests, and process/plugin guardrails.

use eframe::egui::{Key, Modifiers};
use tiny_git::SyncVerb;

use super::{
    ALT, COMMAND, COMMAND_ALT, COMMAND_SHIFT, CTRL, CTRL_SHIFT, Command, SHIFT_ALT, command, keys,
    shell_first, welcome,
};
use crate::app::{Action, FoldOp, OnActive, SideView};
use crate::editor::edit_ops::Op;
use crate::shell::overlay::{NameFor, OverlayKind};

pub const COMMANDS: &[Command] = &[
    welcome("Go to File…", shell_first(COMMAND, Key::P), || {
        Action::Open(OverlayKind::Files)
    }),
    welcome(
        "Go to Symbol in Workspace…",
        shell_first(COMMAND, Key::T),
        || Action::Open(OverlayKind::Symbols),
    ),
    welcome("Show All Commands", keys(COMMAND_SHIFT, Key::P), || {
        Action::Open(OverlayKind::Commands)
    }),
    welcome("File: Open Recent…", keys(COMMAND_ALT, Key::P), || {
        Action::Open(OverlayKind::Recent)
    }),
    welcome("Search: Find in Files", keys(COMMAND_SHIFT, Key::F), || {
        Action::FocusSearch
    }),
    command(
        "Search: Replace in Files",
        keys(COMMAND_SHIFT, Key::H),
        || Action::FocusReplaceInFiles,
    ),
    command("Edit: Find", shell_first(COMMAND, Key::F), || {
        Action::EditorFind { replace: false }
    }),
    command("Edit: Replace", keys(COMMAND_ALT, Key::F), || {
        Action::EditorFind { replace: true }
    }),
    command(
        "Go to Symbol in Editor…",
        keys(COMMAND_SHIFT, Key::O),
        || Action::Open(OverlayKind::FileSymbols),
    ),
    command("Go to Line…", shell_first(CTRL, Key::G), || {
        Action::Open(OverlayKind::GotoLine)
    }),
    command(
        "Selection: Add Next Occurrence",
        shell_first(COMMAND, Key::D),
        || Action::AddNextOccurrence,
    ),
    command(
        "Edit: Toggle Line Comment",
        keys(COMMAND, Key::Slash),
        || Action::Edit(Op::ToggleLineComment),
    ),
    command(
        "Edit: Toggle Block Comment",
        keys(SHIFT_ALT, Key::A),
        || Action::Edit(Op::ToggleBlockComment),
    ),
    command(
        "Edit: Indent Line",
        keys(COMMAND, Key::CloseBracket),
        || Action::Edit(Op::Indent),
    ),
    command(
        "Edit: Outdent Line",
        keys(COMMAND, Key::OpenBracket),
        || Action::Edit(Op::Outdent),
    ),
    command("Edit: Move Line Up", keys(ALT, Key::ArrowUp), || {
        Action::Edit(Op::MoveLineUp)
    }),
    command("Edit: Move Line Down", keys(ALT, Key::ArrowDown), || {
        Action::Edit(Op::MoveLineDown)
    }),
    command("Edit: Copy Line Up", keys(SHIFT_ALT, Key::ArrowUp), || {
        Action::Edit(Op::CopyLineUp)
    }),
    command(
        "Edit: Copy Line Down",
        keys(SHIFT_ALT, Key::ArrowDown),
        || Action::Edit(Op::CopyLineDown),
    ),
    command("Edit: Delete Line", keys(COMMAND_SHIFT, Key::K), || {
        Action::Edit(Op::DeleteLine)
    }),
    command("Format Document", keys(SHIFT_ALT, Key::F), || {
        Action::Format { selection: false }
    }),
    command("Format Selection", None, || Action::Format {
        selection: true,
    }),
    command("Fold", keys(COMMAND_ALT, Key::OpenBracket), || {
        Action::Fold(FoldOp::Fold)
    }),
    command("Unfold", keys(COMMAND_ALT, Key::CloseBracket), || {
        Action::Fold(FoldOp::Unfold)
    }),
    command("Fold All", None, || Action::Fold(FoldOp::FoldAll)),
    command("Unfold All", None, || Action::Fold(FoldOp::UnfoldAll)),
    command("File: New File…", shell_first(COMMAND, Key::N), || {
        Action::OnActive(OnActive::NewFile)
    }),
    command("File: New Folder…", None, || {
        Action::OnActive(OnActive::NewFolder)
    }),
    command("File: New Window", keys(COMMAND_SHIFT, Key::N), || {
        Action::NewWindow
    }),
    command("File: Open…", shell_first(COMMAND, Key::O), || {
        Action::PromptOpenFileOrFolder
    }),
    command("File: Open Folder…", keys(COMMAND_ALT, Key::O), || {
        Action::PromptOpenFolder
    }),
    command("File: Open Workspace from File…", None, || {
        Action::PromptOpenWorkspaceFile
    }),
    command("File: Add Folder to Workspace…", None, || {
        Action::PromptAddFolderToWorkspace
    }),
    command("File: Save Workspace As…", None, || {
        Action::PromptSaveWorkspaceAs
    }),
    command("File: Duplicate Workspace", None, || {
        Action::DuplicateWorkspace
    }),
    command("File: Save", shell_first(COMMAND, Key::S), || Action::Save),
    command("File: Save As…", keys(COMMAND_SHIFT, Key::S), || {
        Action::PromptSaveAs
    }),
    command("File: Save All", keys(COMMAND_ALT, Key::S), || {
        Action::SaveAll
    }),
    command("File: Toggle Auto Save", None, || Action::ToggleAutoSave),
    command("File: Revert File", None, || Action::RevertFile),
    command("File: Close Folder", None, || Action::CloseWorkspace),
    command("Window: Close Window", keys(COMMAND_SHIFT, Key::W), || {
        Action::CloseWindow
    }),
    command("Edit: Undo", keys(COMMAND, Key::Z), || Action::Undo),
    command("Edit: Redo", keys(COMMAND_SHIFT, Key::Z), || Action::Redo),
    command("File: Rename…", keys(Modifiers::NONE, Key::F2), || {
        Action::OnActive(OnActive::Rename)
    }),
    command("File: Duplicate", None, || {
        Action::OnActive(OnActive::Duplicate)
    }),
    command("File: Delete", None, || Action::OnActive(OnActive::Delete)),
    command("File: Undo File Operation", None, || {
        Action::UndoFileOperation
    }),
    command("File: Restore Deleted…", None, || {
        Action::Open(OverlayKind::Deleted)
    }),
    command("File: Copy Path", None, || {
        Action::OnActive(OnActive::CopyPath)
    }),
    command("File: Copy Relative Path", None, || {
        Action::OnActive(OnActive::CopyRelativePath)
    }),
    command("File: Reveal in Finder", None, || {
        Action::OnActive(OnActive::Reveal)
    }),
    command("View: Show File Timeline", None, || {
        Action::Open(OverlayKind::Timeline)
    }),
    command("Git: Switch Branch…", None, || {
        Action::Open(OverlayKind::Branches)
    }),
    command("Git: Stage All Changes", None, || Action::StageAll),
    command("Git: Unstage All Changes", None, || Action::UnstageAll),
    command("Git: Commit", None, || Action::Commit),
    command("Git: Fetch", None, || Action::Sync(SyncVerb::Fetch)),
    command("Git: Pull", None, || Action::Sync(SyncVerb::Pull)),
    command("Git: Push", None, || Action::Sync(SyncVerb::Push)),
    command("Git: Stash Changes", None, || Action::Stash),
    command("Git: Pop Latest Stash", None, || Action::PopStash),
    command("Go: Back", keys(COMMAND_ALT, Key::ArrowLeft), || {
        Action::JumpBack
    }),
    command("Go: Forward", keys(COMMAND_ALT, Key::ArrowRight), || {
        Action::JumpForward
    }),
    welcome("Go to Next Change", keys(Modifiers::NONE, Key::F7), || {
        Action::NextChange(true)
    }),
    command(
        "Go to Previous Change",
        keys(Modifiers::SHIFT, Key::F7),
        || Action::NextChange(false),
    ),
    command("Go to Definition", keys(Modifiers::NONE, Key::F12), || {
        Action::GoToDefinition
    }),
    command("Go to References", keys(Modifiers::SHIFT, Key::F12), || {
        Action::FindReferences
    }),
    command("Rename Symbol", None, || Action::RenameSymbol),
    command("Quick Fix…", keys(COMMAND, Key::Period), || {
        Action::QuickFix
    }),
    command("Language Server: Restart", None, || {
        Action::RestartLanguageServer
    }),
    command("Trigger Suggest", shell_first(CTRL, Key::Space), || {
        Action::TriggerSuggest
    }),
    command("Problems: Show Errors and Warnings", None, || {
        Action::ShowProblems
    }),
    command("Tasks: Run Task…", keys(COMMAND_SHIFT, Key::B), || {
        Action::Open(OverlayKind::Tasks)
    }),
    command("Testing: Run Tests", keys(COMMAND_SHIFT, Key::T), || {
        Action::RunTests
    }),
    command(
        "View: Show Source Control",
        keys(CTRL_SHIFT, Key::G),
        || Action::ShowView(SideView::SourceControl),
    ),
    command("View: Show Files", keys(COMMAND_SHIFT, Key::E), || {
        Action::ShowView(SideView::Files)
    }),
    command("View: Show Plugins", keys(COMMAND_SHIFT, Key::X), || {
        Action::ShowView(SideView::Plugins)
    }),
    command(
        "View: Toggle Side Bar",
        shell_first(COMMAND, Key::B),
        || Action::ToggleSidebar,
    ),
    command("View: Toggle Sticky Scroll", None, || {
        Action::ToggleStickyScroll
    }),
    command("View: Toggle Inline Error Lens", None, || {
        Action::ToggleErrorLens
    }),
    command("View: Toggle Bracket Colorization", None, || {
        Action::ToggleBracketColorization
    }),
    command("View: Toggle Linked Editing", None, || {
        Action::ToggleLinkedEditing
    }),
    command(
        "View: Toggle Word Wrap",
        keys(Modifiers::ALT, Key::Z),
        || Action::ToggleWordWrap,
    ),
    command(
        "View: Split Editor",
        keys(COMMAND_ALT, Key::Backslash),
        || Action::SplitEditor,
    ),
    command("View: Next Tab", keys(CTRL, Key::Tab), || {
        Action::CycleTab(true)
    }),
    command("View: Previous Tab", keys(CTRL_SHIFT, Key::Tab), || {
        Action::CycleTab(false)
    }),
    command("View: Close Tab", shell_first(COMMAND, Key::W), || {
        Action::CloseTab
    }),
    command("View: Close Other Tabs", None, || {
        Action::OnActive(OnActive::CloseOtherTabs)
    }),
    command("View: Close All Tabs", None, || Action::CloseAllTabs),
    command("View: Toggle Terminal", keys(CTRL, Key::Backtick), || {
        Action::ToggleTerminal
    }),
    welcome(
        "Terminal: New Terminal",
        keys(CTRL_SHIFT, Key::Backtick),
        || Action::NewTerminal,
    ),
    command(
        "Terminal: Split Terminal",
        shell_first(COMMAND, Key::Backslash),
        || Action::SplitTerminal,
    ),
    command("Terminal: Find in Terminal", None, || {
        Action::Terminal(crate::app::TerminalDo::Find)
    }),
    command("Terminal: Clear Terminal", None, || {
        Action::Terminal(crate::app::TerminalDo::Clear)
    }),
    command("Terminal: Rename Terminal…", None, || {
        Action::RenameTerminal
    }),
    command("Terminal: Close Terminal", None, || Action::CloseTerminal),
    command("View: Toggle Maximized Panel", None, || {
        Action::ToggleMaximizeTerminal
    }),
    command("Browser: New Tab", None, || {
        Action::OpenBrowser(String::new())
    }),
    command(
        "Markdown: Open Preview",
        keys(COMMAND_SHIFT, Key::V),
        || Action::PreviewMarkdown,
    ),
    command("HTML: Open Live Preview", None, || Action::PreviewMarkdown),
    command("Profiles: Switch Profile…", None, || {
        Action::Open(OverlayKind::Profiles)
    }),
    command("Profiles: Create Profile…", None, || {
        Action::Open(OverlayKind::Prompt(NameFor::NewProfile))
    }),
    command("Developer: Open Process Explorer", None, || {
        Action::OpenProcessExplorer
    }),
    command("Help: Start Extension Bisect", None, || {
        Action::StartPluginBisect
    }),
    command("Help: Stop Extension Bisect", None, || {
        Action::StopPluginBisect
    }),
    welcome(
        "Preferences: Open Settings",
        shell_first(COMMAND, Key::Comma),
        || Action::OpenSettings,
    ),
    command("Preferences: Open Settings (TOML)", None, || {
        Action::OpenSettingsToml
    }),
    command("Preferences: Color Theme", None, || {
        Action::Open(OverlayKind::Themes)
    }),
    command(
        "Preferences: Larger Text",
        keys(COMMAND, Key::Equals),
        || Action::Zoom(1),
    ),
    command(
        "Preferences: Smaller Text",
        keys(COMMAND, Key::Minus),
        || Action::Zoom(-1),
    ),
    command(
        "Preferences: Reset Text Size",
        keys(COMMAND, Key::Num0),
        || Action::Zoom(0),
    ),
    command("Agent: Open Chat as Editor", None, || {
        Action::OpenChatEditor
    }),
    command("Agent: Move Chat to Right Panel", None, || {
        Action::MoveChatToPanel
    }),
    welcome("Agent: Open", shell_first(COMMAND, Key::L), || {
        Action::OpenAgent
    }),
    command("View: Toggle Agent Panel", None, || {
        Action::ToggleAgentPanel
    }),
    command("Help: Welcome", None, || Action::OpenWelcome),
    command("Refresh", None, || Action::Refresh),
];
