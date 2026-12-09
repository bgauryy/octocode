//! The editor: file buffers and viewers, the tree, history, undo, merge conflicts, syntax colors,
//! bracket pairs, sticky scroll, linked tags, multi-cursor, import rewrites, timeline and file ops.

pub(crate) mod brackets;
pub(crate) use tiny_core::buffer::piece as buffer;
pub(crate) use tiny_core::fs::conflict;
pub(crate) mod edit_ops;
pub(crate) use tiny_core::fs as fileops;
pub(crate) mod files;
pub(crate) mod find;
pub(crate) mod highlight;
pub(crate) use tiny_core::buffer::history;
pub(crate) use tiny_core::buffer::indent;
pub(crate) use tiny_core::fs::imports;
pub(crate) mod linked_tags;
pub(crate) mod multi_cursor;
pub(crate) mod prefs;
pub(crate) mod selection_expand;
pub(crate) mod sticky;
pub(crate) use tiny_core::fs::undo;
pub(crate) use tiny_core::timeline;
pub(crate) mod view;
