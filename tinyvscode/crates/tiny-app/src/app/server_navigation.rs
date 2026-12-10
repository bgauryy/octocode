//! Server navigation replies follow the asynchronous file open result.
use super::{App, tabs::Tab};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tiny_core::lsp::ServerReply;

pub(crate) struct PendingNavigation {
    pub(crate) generation: u64,
    path: PathBuf,
    reply: ServerReply,
}

impl App {
    pub(super) fn open_server_document(
        &mut self,
        generation: u64,
        params: &Value,
        reply: ServerReply,
    ) {
        let path = params["uri"].as_str().and_then(tiny_core::lsp::path_of);
        let safe = path.filter(|path| {
            params["external"] != true
                && self.owning_root(path).is_some_and(|(root, restricted)| {
                    !restricted
                        && path.strip_prefix(root).is_ok_and(|relative| {
                            crate::editor::fileops::confined(root, relative).is_ok()
                        })
                })
        });
        let Some(path) = safe else {
            return;
        };
        if self.lsp.navigation.len() >= self.notifications.center.limits().history {
            return;
        }
        let line = params["selection"]["start"]["line"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(|n| n.saturating_add(1));
        self.lsp.navigation.push(PendingNavigation {
            generation,
            path: path.clone(),
            reply,
        });
        self.open_text(&path, line, params["takeFocus"] == true);
        if !self.opening_paths.contains_key(&path) {
            self.finish_server_navigation(&path);
        }
    }

    pub(super) fn finish_server_navigation(&mut self, path: &Path) {
        let success = self
            .tabs
            .iter()
            .any(|tab| matches!(tab, Tab::Editor(_) | Tab::Viewer(_)) && tab.path() == Some(path));
        let mut index = 0;
        while index < self.lsp.navigation.len() {
            if self.lsp.navigation[index].path != path {
                index += 1;
                continue;
            }
            let pending = self.lsp.navigation.remove(index);
            if self.lsp.is_current(pending.generation) {
                pending.reply.answer(json!({"success":success}));
            }
        }
    }
}
