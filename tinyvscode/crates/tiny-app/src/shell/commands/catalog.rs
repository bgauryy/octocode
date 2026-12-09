//! The first half of the command catalog: navigation, editing and files. The second half is
//! in [`super::workbench`]; [`super::COMMANDS`] joins them.

use eframe::egui::{Key, Modifiers};

use super::{
    ALT, COMMAND, COMMAND_ALT, COMMAND_SHIFT, CTRL, Command, NONE, SHIFT_ALT, Scope, chord,
    command, keys, per, per_mods, scoped, shell_first, welcome,
};
use crate::app::{Action, FoldOp, OnActive};
use crate::editor::edit_ops::Op;
use crate::shell::overlay::OverlayKind;

pub(super) const EDITING: &[Command] = &[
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
    welcome("File: Open Recent…", shell_first(CTRL, Key::R), || {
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
    command(
        "Edit: Replace",
        per(keys(COMMAND_ALT, Key::F), keys(COMMAND, Key::H)),
        || Action::EditorFind { replace: true },
    ),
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
    scoped(
        "Selection: Expand Selection",
        keys(SHIFT_ALT, Key::ArrowRight),
        Scope::Editor,
        || Action::SelectionStep { expand: true },
    ),
    scoped(
        "Selection: Shrink Selection",
        keys(SHIFT_ALT, Key::ArrowLeft),
        Scope::Editor,
        || Action::SelectionStep { expand: false },
    ),
    scoped(
        "Go to Bracket",
        keys(COMMAND_SHIFT, Key::Backslash),
        Scope::Editor,
        || Action::GoToBracket,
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
    command("Format Selection", chord(Key::K, COMMAND, Key::F), || {
        Action::Format { selection: true }
    }),
    command(
        "Fold",
        per_mods(COMMAND_ALT, COMMAND_SHIFT, Key::OpenBracket),
        || Action::Fold(FoldOp::Fold),
    ),
    command(
        "Unfold",
        per_mods(COMMAND_ALT, COMMAND_SHIFT, Key::CloseBracket),
        || Action::Fold(FoldOp::Unfold),
    ),
    command("Fold All", chord(Key::K, COMMAND, Key::Num0), || {
        Action::Fold(FoldOp::FoldAll)
    }),
    command("Unfold All", chord(Key::K, COMMAND, Key::J), || {
        Action::Fold(FoldOp::UnfoldAll)
    }),
    command("File: New File…", shell_first(COMMAND, Key::N), || {
        Action::OnActive(OnActive::NewFile)
    }),
    command("File: New Folder…", NONE, || {
        Action::OnActive(OnActive::NewFolder)
    }),
    command("File: New Window", keys(COMMAND_SHIFT, Key::N), || {
        Action::NewWindow
    }),
    command("File: Open…", shell_first(COMMAND, Key::O), || {
        Action::PromptOpenFileOrFolder
    }),
    command(
        "File: Open Folder…",
        chord(Key::K, COMMAND, Key::O),
        || Action::PromptOpenFolder,
    ),
    command("File: Open Workspace from File…", NONE, || {
        Action::PromptOpenWorkspaceFile
    }),
    command("File: Add Folder to Workspace…", NONE, || {
        Action::PromptAddFolderToWorkspace
    }),
    command("File: Save Workspace As…", NONE, || {
        Action::PromptSaveWorkspaceAs
    }),
    command("File: Duplicate Workspace", NONE, || {
        Action::DuplicateWorkspace
    }),
    command("File: Save", shell_first(COMMAND, Key::S), || Action::Save),
    command("File: Save As…", keys(COMMAND_SHIFT, Key::S), || {
        Action::PromptSaveAs
    }),
    command(
        "File: Save All",
        per(
            keys(COMMAND_ALT, Key::S),
            chord(Key::K, Modifiers::NONE, Key::S),
        ),
        || Action::SaveAll,
    ),
    command("File: Toggle Auto Save", NONE, || Action::ToggleAutoSave),
    command("File: Revert File", NONE, || Action::RevertFile),
    command(
        "File: Close Folder",
        chord(Key::K, Modifiers::NONE, Key::F),
        || Action::CloseWorkspace,
    ),
    command("Window: Close Window", keys(COMMAND_SHIFT, Key::W), || {
        Action::CloseWindow
    }),
    command("Edit: Undo", keys(COMMAND, Key::Z), || Action::Undo),
    command(
        "Edit: Redo",
        per(keys(COMMAND_SHIFT, Key::Z), keys(COMMAND, Key::Y)),
        || Action::Redo,
    ),
    scoped(
        "File: Rename…",
        keys(Modifiers::NONE, Key::F2),
        Scope::Files,
        || Action::OnActive(OnActive::Rename),
    ),
    command("File: Duplicate", NONE, || {
        Action::OnActive(OnActive::Duplicate)
    }),
    command("File: Delete", NONE, || Action::OnActive(OnActive::Delete)),
    command("File: Undo File Operation", NONE, || {
        Action::UndoFileOperation
    }),
    command("File: Restore Deleted…", NONE, || {
        Action::Open(OverlayKind::Deleted)
    }),
    command("File: Copy Path", NONE, || {
        Action::OnActive(OnActive::CopyPath)
    }),
    command("File: Copy Relative Path", NONE, || {
        Action::OnActive(OnActive::CopyRelativePath)
    }),
    command(
        "File: Reveal in Finder",
        per(keys(COMMAND_ALT, Key::R), keys(SHIFT_ALT, Key::R)),
        || Action::OnActive(OnActive::Reveal),
    ),
    command("View: Show File Timeline", NONE, || {
        Action::Open(OverlayKind::Timeline)
    }),
];
