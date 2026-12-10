//! The second half of the command catalog: Git, language features, views, terminals,
//! preferences and the agent.

use eframe::egui::{Key, Modifiers};
use tiny_core::git::SyncVerb;

use super::{
    ALT, COMMAND, COMMAND_ALT, COMMAND_SHIFT, CTRL, CTRL_COMMAND, CTRL_SHIFT, Command, NONE,
    SHIFT_ALT, Scope, chord, command, keys, per, per_mods, scoped, shell_first, welcome,
};
use crate::app::{Action, OnActive, SideView};
use crate::shell::overlay::{NameFor, OverlayKind};

pub(super) const WORKBENCH: &[Command] = &[
    command("Debug: Open Debugger", keys(COMMAND_SHIFT, Key::D), || {
        Action::ShowDebugger
    }),
    command(
        "Debug: Start or Continue",
        keys(Modifiers::NONE, Key::F5),
        || Action::DebugStartContinue,
    ),
    command(
        "Debug: Toggle Breakpoint",
        keys(Modifiers::NONE, Key::F9),
        || Action::DebugToggleBreakpoint,
    ),
    command("Debug: Step Over", keys(Modifiers::NONE, Key::F10), || {
        Action::DebugControl("next")
    }),
    command("Debug: Step Into", keys(Modifiers::NONE, Key::F11), || {
        Action::DebugControl("stepIn")
    }),
    command("Debug: Step Out", keys(Modifiers::SHIFT, Key::F11), || {
        Action::DebugControl("stepOut")
    }),
    command("Debug: Stop", keys(Modifiers::SHIFT, Key::F5), || {
        Action::DebugControl("stop")
    }),
    command("Debug: Open Console", NONE, || Action::ShowDebugConsole),
    command("Git: Switch Branch…", NONE, || {
        Action::Open(OverlayKind::Branches)
    }),
    command("Git: Stage All Changes", NONE, || Action::StageAll),
    command("Git: Unstage All Changes", NONE, || Action::UnstageAll),
    command("Git: Commit", NONE, || Action::Commit),
    command("Git: Fetch", NONE, || Action::Sync(SyncVerb::Fetch)),
    command("Git: Pull", NONE, || Action::Sync(SyncVerb::Pull)),
    command("Git: Push", NONE, || Action::Sync(SyncVerb::Push)),
    command("Git: Stash Changes", NONE, || Action::Stash),
    command("Git: Pop Latest Stash", NONE, || Action::PopStash),
    command(
        "Go: Back",
        per(keys(CTRL, Key::Minus), keys(ALT, Key::ArrowLeft)),
        || Action::JumpBack,
    ),
    command(
        "Go: Forward",
        per(keys(CTRL_SHIFT, Key::Minus), keys(ALT, Key::ArrowRight)),
        || Action::JumpForward,
    ),
    welcome("Go to Next Change", keys(ALT, Key::F5), || {
        Action::NextChange(true)
    }),
    command("Go to Previous Change", keys(SHIFT_ALT, Key::F5), || {
        Action::NextChange(false)
    }),
    command("Go to Definition", keys(Modifiers::NONE, Key::F12), || {
        Action::GoToDefinition
    }),
    command("Go to Declaration", NONE, || {
        Action::LspNavigate(tiny_core::lsp::NavTarget::Declaration)
    }),
    command("Go to Type Definition", NONE, || {
        Action::LspNavigate(tiny_core::lsp::NavTarget::TypeDefinition)
    }),
    command("Go to Implementation", keys(COMMAND, Key::F12), || {
        Action::LspNavigate(tiny_core::lsp::NavTarget::Implementation)
    }),
    command("Go to References", keys(Modifiers::SHIFT, Key::F12), || {
        Action::FindReferences
    }),
    scoped(
        "Rename Symbol",
        keys(Modifiers::NONE, Key::F2),
        Scope::Editor,
        || Action::RenameSymbol,
    ),
    command("Quick Fix…", keys(COMMAND, Key::Period), || {
        Action::QuickFix
    }),
    command("Language Server: Restart", NONE, || {
        Action::RestartLanguageServer
    }),
    command("Trigger Suggest", shell_first(CTRL, Key::Space), || {
        Action::TriggerSuggest
    }),
    command(
        "Problems: Show Errors and Warnings",
        keys(COMMAND_SHIFT, Key::M),
        || Action::ShowProblems,
    ),
    command("Tasks: Run Task…", keys(COMMAND_SHIFT, Key::B), || {
        Action::Open(OverlayKind::Tasks)
    }),
    command(
        "Testing: Run Tests",
        chord(Key::Semicolon, Modifiers::NONE, Key::A),
        || Action::RunTests,
    ),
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
    command("View: Toggle Sticky Scroll", NONE, || {
        Action::ToggleStickyScroll
    }),
    command("View: Toggle Inlay Hints", NONE, || {
        Action::ToggleInlayHints
    }),
    command("View: Toggle Inline Error Lens", NONE, || {
        Action::ToggleErrorLens
    }),
    command("View: Toggle Bracket Colorization", NONE, || {
        Action::ToggleBracketColorization
    }),
    command("View: Toggle Linked Editing", NONE, || {
        Action::ToggleLinkedEditing
    }),
    command(
        "View: Toggle Word Wrap",
        keys(Modifiers::ALT, Key::Z),
        || Action::ToggleWordWrap,
    ),
    command("View: Split Editor", keys(COMMAND, Key::Backslash), || {
        Action::SplitEditor
    }),
    command("View: Next Tab", keys(CTRL, Key::Tab), || {
        Action::CycleTab(true)
    }),
    command("View: Previous Tab", keys(CTRL_SHIFT, Key::Tab), || {
        Action::CycleTab(false)
    }),
    command("View: Close Tab", shell_first(COMMAND, Key::W), || {
        Action::CloseTab
    }),
    command(
        "View: Close Other Tabs",
        per(keys(COMMAND_ALT, Key::T), NONE),
        || Action::OnActive(OnActive::CloseOtherTabs),
    ),
    command(
        "View: Close All Tabs",
        chord(Key::K, COMMAND, Key::W),
        || Action::CloseAllTabs,
    ),
    command("View: Toggle Terminal", keys(CTRL, Key::Backtick), || {
        Action::ToggleTerminal
    }),
    welcome(
        "Terminal: New Terminal",
        keys(CTRL_SHIFT, Key::Backtick),
        || Action::NewTerminal,
    ),
    scoped(
        "Terminal: Split Terminal",
        per(
            keys(COMMAND, Key::Backslash),
            keys(COMMAND_SHIFT, Key::Num5),
        ),
        Scope::Terminal,
        || Action::SplitTerminal,
    ),
    scoped(
        "Terminal: Find in Terminal",
        per_mods(COMMAND, COMMAND_SHIFT, Key::F),
        Scope::Terminal,
        || Action::Terminal(crate::app::TerminalDo::Find),
    ),
    scoped(
        "Terminal: Clear Terminal",
        per_mods(COMMAND, COMMAND_SHIFT, Key::K),
        Scope::Terminal,
        || Action::Terminal(crate::app::TerminalDo::Clear),
    ),
    command("Terminal: Rename Terminal…", NONE, || {
        Action::RenameTerminal
    }),
    command("Terminal: Close Terminal", NONE, || Action::CloseTerminal),
    command("View: Toggle Maximized Panel", NONE, || {
        Action::ToggleMaximizeTerminal
    }),
    command("Browser: New Tab", NONE, || {
        Action::OpenBrowser(String::new())
    }),
    command(
        "Markdown: Open Preview",
        keys(COMMAND_SHIFT, Key::V),
        || Action::PreviewMarkdown,
    ),
    command("HTML: Open Live Preview", NONE, || Action::PreviewMarkdown),
    command("Profiles: Switch Profile…", NONE, || {
        Action::Open(OverlayKind::Profiles)
    }),
    command("Profiles: Create Profile…", NONE, || {
        Action::Open(OverlayKind::Prompt(NameFor::NewProfile))
    }),
    command("Developer: Open Process Explorer", NONE, || {
        Action::OpenProcessExplorer
    }),
    command("Help: Start Extension Bisect", NONE, || {
        Action::StartPluginBisect
    }),
    command("Help: Stop Extension Bisect", NONE, || {
        Action::StopPluginBisect
    }),
    welcome(
        "Preferences: Open Settings",
        shell_first(COMMAND, Key::Comma),
        || Action::OpenSettings,
    ),
    command("Preferences: Open Settings (TOML)", NONE, || {
        Action::OpenSettingsToml
    }),
    command(
        "Preferences: Open Keyboard Shortcuts",
        chord(Key::K, COMMAND, Key::S),
        || Action::OpenKeyboardShortcuts,
    ),
    command(
        "Preferences: Color Theme",
        chord(Key::K, COMMAND, Key::T),
        || Action::Open(OverlayKind::Themes),
    ),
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
    command("Agent: Add Editor Context to Chat", NONE, || {
        Action::AttachEditorContext
    }),
    command("AI Chat: Open CLI Panel", keys(COMMAND, Key::L), || {
        Action::OpenCliChat
    }),
    command("Agent: Open Chat as Editor", NONE, || {
        Action::OpenChatEditor
    }),
    command("Agent: Move Chat to Right Panel", NONE, || {
        Action::MoveChatToPanel
    }),
    // VS Code's Open Chat and Toggle Secondary Side Bar.
    welcome(
        "Agent: Open",
        per_mods(CTRL_COMMAND, COMMAND_ALT, Key::I),
        || Action::OpenAgent,
    ),
    command(
        "View: Toggle Agent Panel",
        keys(COMMAND_ALT, Key::B),
        || Action::ToggleAgentPanel,
    ),
    command("Help: Welcome", NONE, || Action::OpenWelcome),
    command("Refresh", NONE, || Action::Refresh),
];
