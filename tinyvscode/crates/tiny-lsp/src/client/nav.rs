//! Extended LSP navigation (`typeDefinition`, `implementation`, `declaration`) and viewport
//! `inlayHint` requests on [`super::Server`].

use std::path::Path;

use anyhow::{Result, anyhow};
use serde_json::json;

use super::requests::at_params;
use super::{Location, RequestId, Server, uri};
use crate::features::{self, InlayHintItem, NavTarget, Position, Range};

impl Server {
    /// Queries `textDocument/typeDefinition`, `textDocument/implementation`, or
    /// `textDocument/declaration` at `at`. `on` runs on the reader thread with all target locations.
    pub fn navigate(
        &mut self,
        target: NavTarget,
        path: &Path,
        at: Position,
        on: impl FnOnce(Result<Vec<Location>>) + Send + 'static,
    ) -> Result<RequestId> {
        self.call(target.method(), at_params(path, at), move |answer| {
            on(answer
                .map(|value| features::locations_of(&value))
                .map_err(|message| anyhow!(message)));
        })
    }

    /// Queries `textDocument/inlayHint` within `range` (typically the visible viewport bucket).
    /// `on` runs on the reader thread with the parsed hints.
    pub fn inlay_hints(
        &mut self,
        path: &Path,
        range: Range,
        on: impl FnOnce(Result<Vec<InlayHintItem>>) + Send + 'static,
    ) -> Result<RequestId> {
        let params = json!({
            "textDocument": { "uri": uri(path) },
            "range": {
                "start": { "line": range.start.line, "character": range.start.character },
                "end": { "line": range.end.line, "character": range.end.character }
            }
        });
        self.call("textDocument/inlayHint", params, move |answer| {
            on(answer
                .map(|value| features::inlay_hints_of(&value))
                .map_err(|message| anyhow!(message)));
        })
    }
}
