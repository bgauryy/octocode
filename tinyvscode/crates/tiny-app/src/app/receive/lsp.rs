//! Dispatch of language-server results and user decisions.
use super::{App, Msg};

impl App {
    pub(super) fn take_lsp_msg(&mut self, msg: Msg) {
        match msg {
            Msg::LspStarted {
                server,
                generation,
                result,
            } => self.on_lsp_started(server, generation, result),
            Msg::LspExited { server, generation } => self.on_lsp_exited(server, generation),
            Msg::Diagnostics {
                generation,
                path,
                version,
                diagnostics,
            } => self.on_diagnostics(generation, path, version, diagnostics),
            Msg::Definition(result) => match result {
                Ok(Some(found)) => self.open_file_at(&found.path, Some(found.line), true),
                Ok(None) => self.notify("No definition found", false),
                Err(err) => self.fail(err),
            },
            Msg::Lsp(path, event) => self.on_lsp_event(path, event),
            Msg::LspSynced {
                generation,
                path,
                revision,
                version,
            } => {
                if self.lsp.is_current(generation) {
                    self.lsp
                        .synced
                        .insert(path, (generation, revision, version));
                }
            }
            Msg::LspEvents(generation, inbox) => self.on_server_events(generation, &inbox),
            Msg::LspEditApplied {
                reply,
                files,
                errors,
            } => {
                reply.answer(serde_json::json!({"applied":errors.is_empty(),"failureReason":errors.join("; ")}));
                self.take(Msg::EditsApplied { files, errors });
            }
            Msg::LspResync(path) => self.lsp_resync(&path),
            Msg::LspInlayRefresh(server) => self.on_lsp_inlay_refresh(&server),
            Msg::LspRss(alerts) => self.on_lsp_rss(alerts),
            Msg::LspPlan(offers) => self.on_lsp_plan(offers),
            Msg::LspChosen {
                key,
                command,
                found,
            } => self.on_lsp_chosen(key, command, found),
            Msg::LspFileOffer { key, offer } => self.on_lsp_file_offer(&key, offer),
            _ => {}
        }
    }
}
