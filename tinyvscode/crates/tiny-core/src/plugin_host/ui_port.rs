//! UI-port boundary for [`crate::plugin_host::AppHost`]: lets `manifest_version = 1` plugins run
//! identically in `--headless` mode ([`NoUiPluginPort`]) and in an open window (`GuiPluginPort`).

use std::path::PathBuf;

use serde::Deserialize;
use serde_json::Value;
use tiny_lsp::{Diagnostic, Severity};

use crate::notify::Notification;

const NO_UI_MESSAGE: &str = "UI operations require an open window";

const fn default_one() -> u32 {
    1
}

/// Wire format for one diagnostic entry passed to `editor.set_diagnostics`.
#[derive(Debug, Clone, Deserialize)]
pub struct RawPluginDiagnostic {
    pub line: u32,
    #[serde(alias = "col", default = "default_one")]
    pub column: u32,
    #[serde(default)]
    pub end_line: Option<u32>,
    #[serde(alias = "end_col", default)]
    pub end_column: Option<u32>,
    #[serde(default)]
    pub severity: String,
    pub message: String,
}

impl RawPluginDiagnostic {
    /// Converts the plugin-supplied 1-based diagnostic payload into a [`Diagnostic`].
    pub fn into_lsp(self) -> Diagnostic {
        let line = self.line.max(1);
        let column = self.column.max(1);
        let end_line = self.end_line.unwrap_or(line).max(line);
        let end_column = self.end_column.unwrap_or(column.saturating_add(1));
        let severity = match self.severity.to_ascii_lowercase().as_str() {
            "error" => Severity::Error,
            "warning" | "warn" => Severity::Warning,
            "hint" => Severity::Hint,
            _ => Severity::Information,
        };
        Diagnostic {
            line,
            column,
            end_line,
            end_column,
            severity,
            message: self.message,
        }
    }
}

/// UI-facing side effects delegated by [`crate::plugin_host::AppHost`] to the hosting window (or
/// [`NoUiPluginPort`] in headless runs).
pub trait PluginUiPort: Send + Sync {
    fn run_in_terminal(&self, plugin: &str, command: &str);
    fn post_notification(&self, notification: Notification) -> bool;
    fn open_form(&self, plugin: &str, title: &str, wrapped_html: String) -> Result<(), String>;
    fn show_panel(&self, plugin: &str, view: &str) -> Result<(), String>;
    fn refresh_view(&self, plugin: &str, view: &str) -> Result<(), String>;
    fn open_file(&self, path: PathBuf, line: Option<u32>) -> Result<(), String>;
    fn set_diagnostics(
        &self,
        plugin: &str,
        path: PathBuf,
        diagnostics: Vec<RawPluginDiagnostic>,
    ) -> Result<(), String>;
    fn clear_diagnostics(&self, plugin: &str, path: Option<PathBuf>) -> Result<(), String>;
    fn editor_active(&self) -> Result<Value, (&'static str, String)>;
    fn editor_read(
        &self,
        path: Option<&str>,
        start_line: Option<usize>,
        max_lines: Option<usize>,
    ) -> Result<Value, (&'static str, String)>;
    fn editor_apply_edit(&self, req: &Value) -> Result<Value, (&'static str, String)>;
}

/// Headless [`PluginUiPort`] used when no GUI window is open.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoUiPluginPort;

impl PluginUiPort for NoUiPluginPort {
    fn run_in_terminal(&self, _plugin: &str, _command: &str) {}

    fn post_notification(&self, _notification: Notification) -> bool {
        false
    }

    fn open_form(&self, _plugin: &str, _title: &str, _wrapped_html: String) -> Result<(), String> {
        Err(NO_UI_MESSAGE.to_owned())
    }

    fn show_panel(&self, _plugin: &str, _view: &str) -> Result<(), String> {
        Err(NO_UI_MESSAGE.to_owned())
    }

    fn refresh_view(&self, _plugin: &str, _view: &str) -> Result<(), String> {
        Err(NO_UI_MESSAGE.to_owned())
    }

    fn open_file(&self, _path: PathBuf, _line: Option<u32>) -> Result<(), String> {
        Err(NO_UI_MESSAGE.to_owned())
    }

    fn set_diagnostics(
        &self,
        _plugin: &str,
        _path: PathBuf,
        _diagnostics: Vec<RawPluginDiagnostic>,
    ) -> Result<(), String> {
        Err(NO_UI_MESSAGE.to_owned())
    }

    fn clear_diagnostics(&self, _plugin: &str, _path: Option<PathBuf>) -> Result<(), String> {
        Err(NO_UI_MESSAGE.to_owned())
    }

    fn editor_active(&self) -> Result<Value, (&'static str, String)> {
        Err(("unavailable", NO_UI_MESSAGE.to_owned()))
    }

    fn editor_read(
        &self,
        _path: Option<&str>,
        _start_line: Option<usize>,
        _max_lines: Option<usize>,
    ) -> Result<Value, (&'static str, String)> {
        Err(("unavailable", NO_UI_MESSAGE.to_owned()))
    }

    fn editor_apply_edit(&self, _req: &Value) -> Result<Value, (&'static str, String)> {
        Err(("unavailable", NO_UI_MESSAGE.to_owned()))
    }
}
