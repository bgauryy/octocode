//! Plugin-contributed diagnostics, merged with the language servers' per file.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tiny_lsp::Diagnostic;

use super::super::super::App;
use super::super::super::tabs::Tab;

impl App {
    /// Updates plugin-contributed diagnostics and merges them with LSP diagnostics.
    pub(crate) fn on_plugin_diagnostics(
        &mut self,
        plugin_id: String,
        path: Option<PathBuf>,
        diagnostics: Vec<Diagnostic>,
    ) {
        match path {
            Some(file) => {
                if diagnostics.is_empty() {
                    self.plugin_diagnostics.remove(&(plugin_id, file.clone()));
                } else {
                    self.plugin_diagnostics
                        .insert((plugin_id, file.clone()), diagnostics);
                }
                self.rebuild_diagnostics_for(&file);
            }
            None => self.clear_plugin_diagnostics(&plugin_id),
        }
    }

    pub(crate) fn clear_plugin_diagnostics(&mut self, plugin_id: &str) {
        let affected: Vec<PathBuf> = self
            .plugin_diagnostics
            .keys()
            .filter(|(pid, _)| pid == plugin_id)
            .map(|(_, path)| path.clone())
            .collect();
        self.plugin_diagnostics
            .retain(|(pid, _), _| pid != plugin_id);
        for path in affected {
            self.rebuild_diagnostics_for(&path);
        }
    }

    /// Merges `lsp_diagnostics[path]` and all `plugin_diagnostics[(_, path)]` into `self.diagnostics`
    /// and updates any open editor tab for `path`.
    pub(crate) fn rebuild_diagnostics_for(&mut self, path: &Path) {
        let mut merged = self.lsp_diagnostics.get(path).cloned().unwrap_or_default();
        for ((_, file), diags) in &self.plugin_diagnostics {
            if file == path {
                merged.extend(diags.iter().cloned());
            }
        }
        let shared = Arc::new(merged.clone());
        for tab in &mut self.tabs {
            if let Tab::Editor(editor) = tab
                && editor.path == path
            {
                editor.view.lsp.set_diagnostics(Arc::clone(&shared));
            }
        }
        if merged.is_empty() {
            self.diagnostics.remove(path);
        } else {
            self.diagnostics.insert(path.to_owned(), merged);
        }
    }
}
