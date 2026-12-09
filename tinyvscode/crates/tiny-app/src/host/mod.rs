//! What the app does for a plugin: [`GuiPluginPort`] bridging [`AppHost`] to the `egui` window,
//! keybinding precedence, UI-thread editor RPCs, and re-exports of `tiny_core::plugin_host`.

pub use tiny_core::codec as forms;
pub use tiny_core::plugin_host::{
    AppHost, PluginUiPort, RawPluginDiagnostic, cli, plugin_key_of, tool_index, triggers, worker,
};
#[cfg(test)]
pub use tiny_core::plugin_host::{inside, ops, plugin_notification};

pub mod keys;
pub mod ops_ui;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_audit;

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, PoisonError};

use eframe::egui::Context;
use serde_json::{Value, json};
use tiny_core::notify::Notification;

use self::ops_ui::{HostUiCall, ask_ui};
use crate::app::Msg;

/// Window-backed [`PluginUiPort`] forwarding UI/editor host calls onto the `egui` message channel.
pub struct GuiPluginPort {
    tx: Mutex<Sender<Msg>>,
    ctx: Context,
}

impl GuiPluginPort {
    pub fn new(tx: Sender<Msg>, ctx: Context) -> Self {
        Self {
            tx: Mutex::new(tx),
            ctx,
        }
    }

    fn tx_clone(&self) -> Sender<Msg> {
        self.tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn send(&self, msg: Msg) -> bool {
        let ok = self
            .tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(msg)
            .is_ok();
        if ok {
            self.ctx.request_repaint();
        }
        ok
    }
}

impl PluginUiPort for GuiPluginPort {
    fn run_in_terminal(&self, plugin: &str, command: &str) {
        let _ = self.send(Msg::PluginTerminal {
            plugin: plugin.to_owned(),
            command: command.to_owned(),
        });
    }

    fn post_notification(&self, notification: Notification) -> bool {
        self.send(Msg::PluginNotification(Box::new(notification)))
    }

    fn open_form(&self, plugin: &str, title: &str, wrapped_html: String) -> Result<(), String> {
        let _ = self.send(Msg::PluginOpenForm {
            plugin: plugin.to_owned(),
            title: title.to_owned(),
            html: wrapped_html,
        });
        Ok(())
    }

    fn show_panel(&self, plugin: &str, view: &str) -> Result<(), String> {
        let _ = self.send(Msg::PluginShowPanel {
            plugin: plugin.to_owned(),
            view: view.to_owned(),
        });
        Ok(())
    }

    fn refresh_view(&self, plugin: &str, view: &str) -> Result<(), String> {
        let _ = self.send(Msg::PluginRefreshView {
            plugin: plugin.to_owned(),
            view: view.to_owned(),
        });
        Ok(())
    }

    fn open_file(&self, path: PathBuf, line: Option<u32>) -> Result<(), String> {
        let _ = self.send(Msg::PluginOpenFile { path, line });
        Ok(())
    }

    fn set_diagnostics(
        &self,
        plugin: &str,
        path: PathBuf,
        diagnostics: Vec<RawPluginDiagnostic>,
    ) -> Result<(), String> {
        let diagnostics = diagnostics
            .into_iter()
            .map(RawPluginDiagnostic::into_lsp)
            .collect();
        let _ = self.send(Msg::PluginDiagnostics {
            plugin: plugin.to_owned(),
            path: Some(path),
            diagnostics,
        });
        Ok(())
    }

    fn clear_diagnostics(&self, plugin: &str, path: Option<PathBuf>) -> Result<(), String> {
        let _ = self.send(Msg::PluginDiagnostics {
            plugin: plugin.to_owned(),
            path,
            diagnostics: Vec::new(),
        });
        Ok(())
    }

    fn editor_active(&self) -> Result<Value, (&'static str, String)> {
        let tx = self.tx_clone();
        match ask_ui(&tx, &self.ctx, |reply| HostUiCall::ActiveEditor { reply }) {
            Some(Some(snap)) => Ok(json!({
                "path": snap.path,
                "language": snap.language,
                "dirty": snap.dirty,
                "revision": snap.revision,
                "cursor": snap.cursor_char,
            })),
            Some(None) => Ok(json!({ "path": Value::Null })),
            None => Err(("timeout", "window did not answer in time".to_owned())),
        }
    }

    fn editor_read(
        &self,
        path: Option<&str>,
        _start_line: Option<usize>,
        _max_lines: Option<usize>,
    ) -> Result<Value, (&'static str, String)> {
        let Some(path) = path else {
            return Err(("invalid_args", "`editor.read` requires `path`".to_owned()));
        };
        let tx = self.tx_clone();
        match ask_ui(&tx, &self.ctx, |reply| HostUiCall::ReadEditor {
            relative: PathBuf::from(path),
            reply,
        }) {
            Some(Ok(Some(snap))) => Ok(json!({
                "path": path,
                "text": snap.text,
                "dirty": snap.dirty,
                "revision": snap.revision,
            })),
            Some(Ok(None)) => Ok(Value::Null),
            Some(Err((code, msg))) => Err((code, msg)),
            None => Err(("timeout", "window did not answer in time".to_owned())),
        }
    }

    fn editor_apply_edit(&self, req: &Value) -> Result<Value, (&'static str, String)> {
        let Some(path) = req.get("path").and_then(Value::as_str) else {
            return Err((
                "invalid_args",
                "`editor.apply_edit` requires `path`".to_owned(),
            ));
        };
        let Some(replacement) = req
            .get("replacement")
            .or_else(|| req.get("text"))
            .and_then(Value::as_str)
        else {
            return Err((
                "invalid_args",
                "`editor.apply_edit` requires `replacement` or `text`".to_owned(),
            ));
        };
        let expected_revision = req.get("expected_revision").and_then(Value::as_u64);
        let start_char = req
            .get("start_char")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok());
        let end_char = req
            .get("end_char")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok());
        let tx = self.tx_clone();
        match ask_ui(&tx, &self.ctx, |reply| HostUiCall::ApplyEdit {
            relative: PathBuf::from(path),
            expected_revision,
            start_char,
            end_char,
            replacement: replacement.to_owned(),
            reply,
        }) {
            Some(Ok(rev)) => Ok(json!({ "revision": rev })),
            Some(Err((code, msg))) => Err((code, msg)),
            None => Err(("timeout", "window did not answer in time".to_owned())),
        }
    }
}
