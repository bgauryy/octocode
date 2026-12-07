//! The entries for a terminal and for a tab of the terminal strip.

use super::{Item, Section};
use crate::app::{Action, TerminalDo};

/// A terminal; it copies only when text is selected.
pub(super) fn terminal(has_selection: bool) -> Vec<Item> {
    let mut list = Vec::new();
    if has_selection {
        list.push(Item::new(
            Section::Clipboard,
            "Copy",
            Action::Terminal(TerminalDo::Copy),
        ));
    }
    list.push(Item::new(
        Section::Clipboard,
        "Paste",
        Action::Terminal(TerminalDo::Paste),
    ));
    list.push(Item::new(
        Section::Clipboard,
        "Select All",
        Action::Terminal(TerminalDo::SelectAll),
    ));
    list.push(
        Item::new(
            Section::Find,
            "Find in Terminal",
            Action::Terminal(TerminalDo::Find),
        )
        .command("Terminal: Find in Terminal"),
    );
    list.push(
        Item::new(Section::Window, "Split Terminal", Action::SplitTerminal)
            .command("Terminal: Split Terminal"),
    );
    list.push(
        Item::new(Section::Window, "New Terminal", Action::NewTerminal)
            .command("Terminal: New Terminal"),
    );
    list.push(
        Item::new(
            Section::Window,
            "Clear",
            Action::Terminal(TerminalDo::Clear),
        )
        .command("Terminal: Clear Terminal"),
    );
    list
}

/// Tab `index` of a strip of `count` terminals.
pub(super) fn tab(index: usize, count: usize) -> Vec<Item> {
    let mut list = vec![
        Item::new(
            Section::New,
            "Split Terminal",
            Action::Terminal(TerminalDo::Split(index)),
        )
        .command("Terminal: Split Terminal"),
        Item::new(
            Section::Modify,
            "Rename",
            Action::Terminal(TerminalDo::Rename(index)),
        ),
        Item::new(
            Section::Modify,
            "Clear",
            Action::Terminal(TerminalDo::ClearAt(index)),
        ),
        Item::new(
            Section::Window,
            "Close",
            Action::Terminal(TerminalDo::Close(index)),
        ),
    ];
    if count > 1 {
        list.push(Item::new(
            Section::Window,
            "Close Others",
            Action::Terminal(TerminalDo::CloseOthers(index)),
        ));
    }
    list
}
