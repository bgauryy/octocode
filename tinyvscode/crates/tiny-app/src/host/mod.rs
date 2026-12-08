//! What the app does for a plugin: [`AppHost`] ([`tiny_plugin::Host`]), worker supervision,
//! lazy `[[trigger]]` activation, keybinding precedence, CSP forms, and `--plugin` CLI.

pub mod cli;
mod cli_sign;
pub mod forms;
pub mod keys;
pub mod ops;
mod ops_ext;
pub mod ops_ui;
pub mod tool_index;
pub mod triggers;
pub mod worker;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_audit;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::{Arc, RwLock};

use eframe::egui::Context;
use serde::Deserialize;
use tiny_config::{Config, Store};
use tiny_git::{DiffKind, Repo};
use tiny_notify::{Level, Notification, Source};
use tiny_plugin::Permission;

use crate::app::Msg;

pub struct AppHost {
    /// Canonical plugin identifier (`manifest.id`).
    pub plugin: String,
    /// Installed plugin directory on disk (`pages/*.html`, `icon.png`, etc.).
    pub dir: Option<PathBuf>,
    pub root: PathBuf,
    pub scratch_dir: PathBuf,
    pub cancel: Arc<AtomicBool>,
    pub restricted: bool,
    pub permissions: Vec<Permission>,
    pub host_permissions: Vec<String>,
    pub repo: Option<Repo>,
    pub store: Option<Arc<Store>>,
    pub config: Arc<RwLock<Config>>,
    pub tx: Sender<Msg>,
    pub ctx: Context,
    /// Notifications posted without a key so far: each gets a key of its own.
    pub unkeyed: u64,
}

/// A plugin's notification keys are `plugin/<name>/key:<its key>`, or `plugin/<name>/#<n>`
/// for the n-th without one. A folder name has no `/`, so one plugin cannot replace
/// another's notification or the app's.
pub fn plugin_key(plugin: &str, key: Option<&str>, unkeyed: u64) -> String {
    match key {
        Some(key) => format!("plugin/{plugin}/key:{key}"),
        None => format!("plugin/{plugin}/#{unkeyed}"),
    }
}

/// The key a plugin gave its notification, from the notification's key: empty when it gave
/// none; `None` when the notification is not that plugin's.
pub fn plugin_key_of<'a>(plugin: &str, full: &'a str) -> Option<&'a str> {
    let rest = full
        .strip_prefix("plugin/")?
        .strip_prefix(plugin)?
        .strip_prefix('/')?;
    match rest.strip_prefix("key:") {
        Some(key) => Some(key),
        None => rest.starts_with('#').then_some(""),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Posted {
    key: Option<String>,
    title: String,
    body: Option<String>,
    level: Option<String>,
    #[serde(default)]
    buttons: Vec<PostedButton>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PostedButton {
    id: String,
    label: String,
}

/// Validates and namespaces a plugin notification payload.
pub fn plugin_notification(plugin: &str, json: &str, unkeyed: u64) -> Option<Notification> {
    let posted: Posted = serde_json::from_str(json).ok()?;
    if posted.title.trim().is_empty() {
        return None;
    }
    let level = match posted.level.as_deref().unwrap_or("info") {
        "info" => Level::Info,
        "success" => Level::Success,
        "warning" => Level::Warning,
        "error" => Level::Error,
        _ => return None,
    };
    let key = plugin_key(plugin, posted.key.as_deref(), unkeyed);
    let mut notification =
        Notification::new(key, posted.title, level, Source::Plugin(plugin.to_owned()));
    notification.body = posted.body.filter(|body| !body.trim().is_empty());
    for (index, button) in posted.buttons.into_iter().enumerate() {
        if button.id.is_empty()
            || button.label.trim().is_empty()
            || button.id == tiny_notify::NEVER_BUTTON
        {
            return None;
        }
        notification = notification.button(button.id, button.label, index == 0);
    }
    Some(notification)
}

/// Confines `relative` inside `root` using [`crate::editor::fileops::confined`] plus canonical
/// symlink containment so neither `..`, `.git`, absolute paths, nor escaping symlinks resolve.
pub fn inside(root: &Path, relative: &str) -> Option<PathBuf> {
    let cleaned = relative.strip_prefix("./").unwrap_or(relative);
    let rel = Path::new(cleaned);
    let joined = crate::editor::fileops::confined(root, rel).ok()?;
    let full = joined.canonicalize().ok()?;
    let real_root = root.canonicalize().ok()?;
    full.starts_with(&real_root).then_some(full)
}

impl tiny_plugin::Host for AppHost {
    fn read_file(&mut self, path: &str) -> Option<Vec<u8>> {
        let full = inside(&self.root, path)?;
        let size = std::fs::metadata(&full).ok()?.len();
        if size > tiny_plugin::MAX_OUTPUT_BYTES as u64 {
            return None;
        }
        std::fs::read(full).ok()
    }

    fn changes(&mut self) -> String {
        let Some(status) = self.repo.as_ref().and_then(|repo| repo.status().ok()) else {
            return String::new();
        };
        let mut lines = String::new();
        for (group, kind) in [
            ("staged", DiffKind::Staged),
            ("changed", DiffKind::Unstaged),
        ] {
            for change in status.changes.iter().filter(|change| change.is_in(kind)) {
                writeln!(
                    lines,
                    "{group}\t{}\t{}",
                    change.letter(kind == DiffKind::Staged),
                    change.path.display()
                )
                .expect("invariant: writing to a String cannot fail");
            }
        }
        lines
    }

    fn diff(&mut self, path: &str, staged: bool) -> Option<String> {
        let repo = self.repo.as_ref()?;
        let status = repo.status().ok()?;
        let kind = if staged {
            DiffKind::Staged
        } else {
            DiffKind::Unstaged
        };
        let change = status.find(Path::new(path), kind)?;
        let diff = repo.diff(change, kind).ok()?;
        let selection: Vec<_> = diff
            .hunks
            .iter()
            .enumerate()
            .map(|(index, hunk)| (index, (0..hunk.lines.len()).collect()))
            .collect();
        diff.patch(&selection, false).ok()?
    }

    fn storage_get(&mut self, key: &str) -> Option<Vec<u8>> {
        self.store
            .as_ref()?
            .plugin_get(&self.plugin, key)
            .ok()
            .flatten()
    }

    fn storage_set(&mut self, key: &str, value: &[u8]) -> bool {
        self.store
            .as_ref()
            .is_some_and(|store| store.plugin_set(&self.plugin, key, value).is_ok())
    }

    fn run_in_terminal(&mut self, command: &str) {
        let asked = self.tx.send(Msg::PluginTerminal {
            plugin: self.plugin.clone(),
            command: command.to_owned(),
        });
        if asked.is_ok() {
            self.ctx.request_repaint();
        }
    }

    fn notify(&mut self, json: &str) -> bool {
        let Some(notification) = plugin_notification(&self.plugin, json, self.unkeyed) else {
            return false;
        };
        if notification.key.contains("/#") {
            self.unkeyed += 1;
        }
        let posted = self
            .tx
            .send(Msg::PluginNotification(Box::new(notification)))
            .is_ok();
        if posted {
            self.ctx.request_repaint();
        }
        posted
    }

    fn call(&mut self, op: &str, req_json: &str) -> String {
        ops::dispatch_call(self, op, req_json)
    }
}
