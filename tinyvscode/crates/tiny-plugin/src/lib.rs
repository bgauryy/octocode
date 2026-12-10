//! `WebAssembly` plugins (`manifest_version = 1` and legacy `api = 2..4`).
//!
//! A plugin runs in the `wasmi` sandbox with no ambient access to files, the network, the clock,
//! or child processes. Every host call runs under a fuel budget (`200M` instructions) and a linear
//! memory ceiling (`64 MiB`), gated by permissions declared in `plugin.toml` and approved by the
//! user in `PLUGIN_GRANTS`.
#![forbid(unsafe_code)]

mod data;
pub mod ed25519;
mod eval_pure;
mod linker;
mod listing;
pub mod manifest;
pub mod net;
pub mod package;
mod running;
mod runtime;
pub mod sig;
pub mod hook_module;
#[cfg(test)]
mod tests;
pub mod view;
mod wasm_check;

use std::path::{Path, PathBuf};

pub use data::{AdapterDecl, LanguageDecl, ServerDecl, SnippetDecl};
pub use eval_pure::{MAX_EVAL_WASM_BYTES, eval_pure};
pub use listing::{MAX_LISTED_BODIES, is_wasm, listing};
pub use manifest::PluginManifest;
pub use runtime::Plugin;
use serde::{Deserialize, Serialize};
pub use view::{
    BadgeTone, NodeRowAction, RowAction, ViewItem, ViewNode, parse_view, parse_view_nodes,
};

/// Instructions one call may execute, in `wasmi` fuel units.
pub const FUEL_PER_CALL: u64 = 200_000_000;
/// The most linear memory a plugin may hold.
pub const MAX_MEMORY_BYTES: usize = 64 << 20;
/// The longest string a plugin may return, and the most the host hands it in one call.
pub const MAX_OUTPUT_BYTES: usize = 4 << 20;
/// The most lines of `tiny.log` output kept between calls of [`Plugin::take_log`].
pub const MAX_LOG_LINES: usize = 200;
pub(crate) const MAX_LOG_LINE_CHARS: usize = 1000;
/// The largest `plugin.toml` read from disk.
pub(crate) const MAX_MANIFEST_BYTES: u64 = 1 << 20;
/// Newest legacy folder interface (`api = 4`).
pub(crate) const API: u32 = 4;
/// Legacy interface that added `[[menu]]`.
pub(crate) const MENU_API: u32 = 3;
/// Legacy interface that added `[[language]]`, `[[server]]`, `placement`, `notify`, and data-only plugins.
pub const LANGUAGE_API: u32 = 4;
/// Oldest legacy folder interface that still loads.
pub(crate) const OLDEST_API: u32 = 2;
/// Legacy event: changed files in the workspace changed.
pub const STATUS_CHANGED: &str = "status-changed";
/// Legacy event: a notification button was clicked.
pub const NOTIFICATION: &str = "notification";

/// Capability permissions a plugin may declare in `plugin.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    /// Read confined files, editor text/selection, and git status/diffs in the workspace.
    ReadWorkspace,
    /// Persist data in plugin storage (`PLUGIN_KV`).
    Storage,
    /// Propose running a command line in a terminal (user confirms).
    Terminal,
    /// Legacy `api = 3..4`: replace selected text from a menu command.
    WriteSelection,
    /// Legacy `api = 4`: post notifications with buttons.
    Notify,
    /// `manifest_version = 1`: apply revision-checked edits or open files in the editor.
    WriteEditor,
    /// `manifest_version = 1`: publish or clear inline diagnostics.
    Diagnostics,
    /// `manifest_version = 1`: post notifications, open local HTML forms, or focus/refresh panels.
    Ui,
    /// `manifest_version = 1`: subscribe to `[[on]]` workspace/editor/git/UI events.
    Events,
    /// `manifest_version = 1`: outbound `HTTP`/`HTTPS` via `net.fetch` restricted to `host_permissions`.
    NetHttp,
    /// `manifest_version = 1`: contribute `MCP` tools and context via `[agent]` / `[[agent.tool]]`.
    Agent,
}

impl Permission {
    /// Legacy `api = 2..4` permissions.
    pub const ALL: [Self; 5] = [
        Self::ReadWorkspace,
        Self::Storage,
        Self::Terminal,
        Self::WriteSelection,
        Self::Notify,
    ];

    /// `manifest_version = 1` permissions.
    pub const ALL_V1: [Self; 9] = [
        Self::ReadWorkspace,
        Self::WriteEditor,
        Self::Diagnostics,
        Self::Storage,
        Self::Ui,
        Self::Events,
        Self::Terminal,
        Self::NetHttp,
        Self::Agent,
    ];

    /// Spelling used in `plugin.toml` and `PLUGIN_GRANTS`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::ReadWorkspace => "read:workspace",
            Self::Storage => "storage",
            Self::Terminal => "terminal",
            Self::WriteSelection => "write:selection",
            Self::Notify => "notify",
            Self::WriteEditor => "write:editor",
            Self::Diagnostics => "diagnostics",
            Self::Ui => "ui",
            Self::Events => "events",
            Self::NetHttp => "net:http",
            Self::Agent => "agent",
        }
    }

    pub(crate) const fn api(self) -> u32 {
        match self {
            Self::ReadWorkspace | Self::Storage | Self::Terminal | Self::WriteSelection => {
                OLDEST_API
            }
            Self::Notify
            | Self::WriteEditor
            | Self::Diagnostics
            | Self::Ui
            | Self::Events
            | Self::NetHttp
            | Self::Agent => LANGUAGE_API,
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }

    pub fn parse_v1(name: &str) -> Option<Self> {
        Self::ALL_V1.into_iter().find(|p| p.name() == name)
    }

    pub(crate) fn of_import(import: &str) -> Option<Self> {
        match import {
            "read_file" | "diff" | "selection" => Some(Self::ReadWorkspace),
            "storage_get" | "storage_set" => Some(Self::Storage),
            "run_in_terminal" => Some(Self::Terminal),
            "notify" => Some(Self::Notify),
            _ => None,
        }
    }

    /// Required permission(s) for a `tiny.call(op, json)` operation (`empty` = free; multi-item = any one suffices).
    pub fn of_call_op(op: &str) -> Option<&'static [Self]> {
        match op {
            "config.get" | "log" => Some(&[]),
            "fs.read" | "fs.list" | "editor.active" | "editor.read" | "editor.selection"
            | "git.status" | "git.diff" => Some(&[Self::ReadWorkspace]),
            "editor.apply_edit" | "editor.open" => Some(&[Self::WriteEditor, Self::WriteSelection]),
            "editor.set_diagnostics" | "editor.clear_diagnostics" => Some(&[Self::Diagnostics]),
            "storage.get" | "storage.set" | "storage.delete" | "storage.list" => {
                Some(&[Self::Storage])
            }
            "ui.notify" => Some(&[Self::Ui, Self::Notify]),
            "ui.open_form" | "ui.open_panel" | "ui.refresh_view" => Some(&[Self::Ui]),
            "net.fetch" => Some(&[Self::NetHttp]),
            "terminal.propose" => Some(&[Self::Terminal]),
            _ => None,
        }
    }
}

/// Menu surface where a `[[menu]]` entry is shown (`where`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MenuPlace {
    File,
    Folder,
    Editor,
    Tab,
    Change,
    Search,
    Terminal,
    /// Footer status-item dropdown (`manifest_version = 1`).
    Status,
    /// Side/right/bottom panel header `⋯` menu (`manifest_version = 1`).
    Panel,
    /// Row inside a plugin view (`manifest_version = 1`).
    PluginRow,
}

impl MenuPlace {
    pub const ALL: [Self; 7] = [
        Self::File,
        Self::Folder,
        Self::Editor,
        Self::Tab,
        Self::Change,
        Self::Search,
        Self::Terminal,
    ];

    pub const ALL_V1: [Self; 10] = [
        Self::File,
        Self::Folder,
        Self::Editor,
        Self::Tab,
        Self::Change,
        Self::Search,
        Self::Terminal,
        Self::Status,
        Self::Panel,
        Self::PluginRow,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Folder => "folder",
            Self::Editor => "editor",
            Self::Tab => "tab",
            Self::Change => "change",
            Self::Search => "search",
            Self::Terminal => "terminal",
            Self::Status => "status",
            Self::Panel => "panel",
            Self::PluginRow => "plugin_row",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|place| place.name() == name)
    }

    pub fn parse_v1(name: &str) -> Option<Self> {
        Self::ALL_V1.into_iter().find(|place| place.name() == name)
    }
}

/// What the app does with the text a menu entry's command returns (`result`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ResultMode {
    #[default]
    Tab,
    Replace,
    Copy,
    Notice,
}

impl ResultMode {
    pub const ALL: [Self; 4] = [Self::Tab, Self::Replace, Self::Copy, Self::Notice];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Tab => "tab",
            Self::Replace => "replace",
            Self::Copy => "copy",
            Self::Notice => "notice",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }
}

/// Host capabilities exposed to a running plugin instance.
pub trait Host: Send {
    fn read_file(&mut self, path: &str) -> Option<Vec<u8>>;
    fn changes(&mut self) -> String;
    fn diff(&mut self, path: &str, staged: bool) -> Option<String>;
    fn storage_get(&mut self, key: &str) -> Option<Vec<u8>>;
    fn storage_set(&mut self, key: &str, value: &[u8]) -> bool;
    fn run_in_terminal(&mut self, command: &str);
    fn notify(&mut self, json: &str) -> bool;

    /// Unified `JSON` envelope dispatcher for `tiny.call(op, req_json)` (`manifest_version = 1`).
    fn call(&mut self, op: &str, req_json: &str) -> String {
        linker::default_host_call(self, op, req_json)
    }
}

/// A host with nothing to offer, for tests and callers with no workspace.
pub struct NoHost;

impl Host for NoHost {
    fn read_file(&mut self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn changes(&mut self) -> String {
        String::new()
    }
    fn diff(&mut self, _: &str, _: bool) -> Option<String> {
        None
    }
    fn storage_get(&mut self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn storage_set(&mut self, _: &str, _: &[u8]) -> bool {
        false
    }
    fn run_in_terminal(&mut self, _: &str) {}
    fn notify(&mut self, _: &str) -> bool {
        false
    }
}

/// A command a plugin contributes to the command palette.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginCommand {
    pub id: String,
    pub title: String,
}

/// Where a `[[view]]` appears (`placement`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Placement {
    #[default]
    Side,
    Right,
    Bottom,
    /// Left activity-rail icon (`at most 1 per plugin`).
    Rail,
}

impl Placement {
    pub const ALL: [Self; 4] = [Self::Side, Self::Right, Self::Bottom, Self::Rail];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Side => "side",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Rail => "rail",
        }
    }
}

/// A view or status-bar item a plugin contributes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PluginView {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(skip)]
    pub placement: Placement,
}

/// An entry a plugin adds to a context, panel, or status menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginMenu {
    pub place: MenuPlace,
    pub command: String,
    pub extensions: Vec<String>,
    pub selection: bool,
    pub result: ResultMode,
}

/// Loads all plugin folders in `dir` in sorted order, isolating per-plugin failures.
pub fn load_dir(
    dir: &Path,
    mut host: impl FnMut(&str) -> Box<dyn Host>,
) -> (Vec<Plugin>, Vec<(PathBuf, String)>) {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("plugin.toml").is_file())
        .collect();
    paths.sort();
    let mut plugins = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        match Plugin::from_folder(&path, host(&name)) {
            Ok(plugin) => plugins.push(plugin),
            Err(err) => errors.push((path, format!("{err:#}"))),
        }
    }
    (plugins, errors)
}
