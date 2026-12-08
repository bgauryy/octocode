//! The editor: file buffers and viewers, the tree, history, undo, merge conflicts, syntax colors,
//! bracket pairs, sticky scroll, linked tags, multi-cursor, import rewrites, timeline and file ops.

pub(crate) mod brackets;
pub(crate) mod buffer;
pub(crate) mod conflict;
pub(crate) mod edit_ops;
pub(crate) mod fileops;
pub(crate) mod files;
pub(crate) mod find;
pub(crate) mod highlight;
pub(crate) mod history;
pub(crate) mod imports;
pub(crate) mod indent;
pub(crate) mod linked_tags;
pub(crate) mod multi_cursor;
pub(crate) mod prefs;
pub(crate) mod sticky;
pub(crate) mod timeline;
pub(crate) mod undo;
pub(crate) mod view;
