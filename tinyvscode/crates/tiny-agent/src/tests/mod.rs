//! Unit and socket tests for `tiny-agent` (`MCP` protocol, built-in tools, proxy, sockets, and plugin tools).

mod acp;
mod ask_and_rpc;
#[cfg(unix)]
mod cancel;
mod dot_paths;
#[cfg(unix)]
mod exec_acp;
mod extended_tools;
mod local_ipc;
mod ocr;
mod plugins;
mod protocol;
mod proxy;
mod qos;
mod sockets;
mod tools;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use crate::mcp::Session;
use crate::plugin_tools::DynamicToolSpec;
use crate::window::{
    CallContext, DISMISSED, Edit, Notice, OcrLines, OcrQuery, ReadResult, SearchMatch, SearchQuery,
    SearchResult, Window,
};

pub(super) struct FakeWindow {
    pub files: BTreeMap<String, (String, bool)>,
    pub opened: Vec<(String, Option<usize>, bool)>,
    pub answer_button: Option<String>,
    pub calls: Vec<(String, Option<String>)>,
    pub search_runs: usize,
    pub stop_after: Option<usize>,
    pub unsaved_skipped: Vec<String>,
    pub dynamic_tools: Vec<DynamicToolSpec>,
    pub plugin_calls: Vec<(String, String, Value)>,
    /// `Some` makes the window offer `ocr`, answering every image with these lines.
    pub ocr_lines: Option<Vec<Value>>,
}

impl FakeWindow {
    pub fn with_files(items: &[(&str, &str, bool)]) -> Self {
        Self {
            files: items
                .iter()
                .map(|(p, t, u)| ((*p).to_owned(), ((*t).to_owned(), *u)))
                .collect(),
            opened: Vec::new(),
            answer_button: Some("yes".to_owned()),
            calls: Vec::new(),
            search_runs: 0,
            stop_after: None,
            unsaved_skipped: Vec::new(),
            dynamic_tools: Vec::new(),
            plugin_calls: Vec::new(),
            ocr_lines: None,
        }
    }

    pub fn record(&mut self, call: &CallContext) {
        self.calls.push((
            call.tool.to_owned(),
            call.client.as_ref().map(|c| c.name.clone()),
        ));
    }
}

impl Window for FakeWindow {
    fn offers(&self, tool: &str) -> bool {
        tool == "ocr" && self.ocr_lines.is_some()
    }

    fn ocr(&mut self, call: &CallContext, query: &OcrQuery) -> Result<OcrLines> {
        self.record(call);
        Ok(OcrLines {
            snapshot: None,
            engine: "fake-ocr".to_owned(),
            languages: query.languages.clone(),
            lines: self.ocr_lines.clone().unwrap_or_default(),
        })
    }

    fn read(
        &mut self,
        call: &CallContext,
        path: &str,
        line: Option<usize>,
        limit: Option<usize>,
    ) -> Result<ReadResult> {
        self.record(call);
        let Some((full, unsaved)) = self.files.get(path).cloned() else {
            bail!("no file `{path}`");
        };
        Ok(ReadResult::from_text(&full, line, limit, Some(unsaved)))
    }

    fn search(&mut self, call: &CallContext, query: &SearchQuery) -> Result<SearchResult> {
        self.record(call);
        self.search_runs += 1;
        let mut matches = Vec::new();
        let mut unread_beyond = false;
        'files: for (path, (text, _)) in &self.files {
            if let Some(prefix) = &query.path
                && path != prefix
                && !path.starts_with(&format!("{prefix}/"))
            {
                continue;
            }
            for (idx, line_text) in text.lines().enumerate() {
                for _ in line_text.match_indices(&query.text) {
                    if self.stop_after.is_some_and(|cap| matches.len() >= cap) {
                        unread_beyond = true;
                        break 'files;
                    }
                    matches.push(SearchMatch {
                        path: path.clone(),
                        line: idx + 1,
                        text: line_text.to_owned(),
                    });
                }
            }
        }
        Ok(SearchResult {
            matches,
            unread_beyond,
            not_searched: self.unsaved_skipped.clone(),
        })
    }

    fn edit(&mut self, call: &CallContext, path: &str, edit: &Edit) -> Result<String> {
        self.record(call);
        let Some((text, _)) = self.files.get_mut(path) else {
            bail!("no file `{path}`");
        };
        let rev = crate::window::file_revision(text.as_bytes());
        crate::window::check_revision(&rev, edit.expected_revision.as_deref(), path)?;
        *text = edit.apply(text)?;
        let next_rev = crate::window::file_revision(text.as_bytes());
        Ok(format!("Saved (revision={next_rev})."))
    }

    fn write(
        &mut self,
        call: &CallContext,
        path: &str,
        content: &str,
        expected_revision: Option<&str>,
    ) -> Result<String> {
        self.record(call);
        if let Some((existing, unsaved)) = self.files.get(path) {
            let rev = crate::window::file_revision(existing.as_bytes());
            if *unsaved && expected_revision != Some(rev.as_str()) {
                bail!(
                    "refusing to overwrite unsaved edits in `{path}` without matching `expectedRevision` (`{rev}`)"
                );
            }
            crate::window::check_revision(&rev, expected_revision, path)?;
        }
        let next_rev = crate::window::file_revision(content.as_bytes());
        self.files
            .insert(path.to_owned(), (content.to_owned(), false));
        Ok(format!("Saved (revision={next_rev})."))
    }

    fn context(&mut self, call: &CallContext) -> Result<Value> {
        self.record(call);
        let tabs: Vec<&str> = self.files.keys().map(String::as_str).collect();
        Ok(json!({ "root": "/work/demo", "activeTab": tabs.first().copied(), "openTabs": tabs }))
    }

    fn open(
        &mut self,
        call: &CallContext,
        path: &str,
        line: Option<usize>,
        diff: bool,
    ) -> Result<String> {
        self.record(call);
        self.opened.push((path.to_owned(), line, diff));
        Ok(String::new())
    }

    fn notify(&mut self, call: &CallContext, _notice: &Notice) -> Result<Option<String>> {
        self.record(call);
        Ok(self.answer_button.clone())
    }

    fn plugin_tools(&self) -> Vec<DynamicToolSpec> {
        self.dynamic_tools.clone()
    }

    fn plugin_tool(
        &mut self,
        call: &CallContext,
        plugin_id: &str,
        tool_name: &str,
        arguments: &Map<String, Value>,
    ) -> Result<Value> {
        self.record(call);
        self.plugin_calls.push((
            plugin_id.to_owned(),
            tool_name.to_owned(),
            Value::Object(arguments.clone()),
        ));
        Ok(json!({
            "plugin": plugin_id,
            "tool": tool_name,
            "args": arguments,
        }))
    }
}

/// How many built-ins a window that offers no host-dependent tool lists.
pub(super) fn always_listed() -> usize {
    crate::tools::TOOLS
        .iter()
        .filter(|tool| !tool.host_offered)
        .count()
}

pub(super) fn call_tool(session: &mut Session, window: &mut FakeWindow, body: Value) -> Value {
    let mut req = Map::new();
    req.insert("jsonrpc".into(), Value::String("2.0".into()));
    req.insert("id".into(), json!(1));
    req.insert("method".into(), Value::String("tools/call".into()));
    req.insert("params".into(), body);
    let line = Value::Object(req).to_string();
    session
        .answer(&line, window)
        .expect("request produces a reply")
}

pub(super) fn result_texts(reply: &Value) -> Vec<String> {
    reply["result"]["content"]
        .as_array()
        .expect("tool content array")
        .iter()
        .map(|item| item["text"].as_str().expect("text item").to_owned())
        .collect()
}

pub(super) struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        // macOS `sockaddr_un.sun_path` caps Unix socket paths at 103 bytes; RAII `Drop` cleans up.
        let dir = PathBuf::from("/tmp").join(format!("ta-{}-{tag}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) const UNUSED_DISMISSED: &str = DISMISSED;

#[test]
fn seven_domains_stay_strictly_acyclic() {
    fn rank(domain: &str) -> Option<u8> {
        Some(match domain {
            "wire" | "local_ipc" | "LocalListener" | "LocalStream" | "rpc" | "socket" => 0,
            "sandbox" | "child_env" | "exec" | "exec_runner" | "proc_group" | "skills" => 1,
            "workspace" | "a2a" | "changeset" | "event" | "memory" | "paths" | "plugin_spec"
            | "search" | "usage" | "window" => 2,
            "mcp" | "workspace_mcp" | "remote_mcp" | "plugin_tools" | "proxy" | "mcp_relay"
            | "skills_server" | "tools" => 3,
            "acp" | "codex" => 4,
            "agent" | "direct" => 5,
            "cli"
            | "agent_mcp"
            | "connect_cli"
            | "launch"
            | "login"
            | "manage_cli"
            | "workspace_mcp_cli"
            | "workspace_providers" => 6,
            _ => return None,
        })
    }
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(p);
            }
        }
    }
    let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    walk(&src_root, &mut files);
    let mut violations = Vec::new();
    for file in files {
        let rel = file.strip_prefix(&src_root).unwrap();
        let Some(top) = rel.components().next().and_then(|c| c.as_os_str().to_str()) else {
            continue;
        };
        let rel_str = rel.to_string_lossy();
        if rel_str.contains("/tests") || rel_str.ends_with("tests.rs") {
            continue;
        }
        let Some(from_rank) = rank(top) else {
            continue;
        };
        let raw = std::fs::read_to_string(&file).unwrap();
        let prod = raw.split("#[cfg(test)]").next().unwrap_or("");
        for line in prod.lines() {
            let code = line.split("//").next().unwrap_or("");
            let mut rest = code;
            while let Some(pos) = rest.find("crate::") {
                let after = &rest[pos + 7..];
                let ident_len = after
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count();
                let sym = &after[..ident_len];
                if let Some(to_rank) = rank(sym)
                    && to_rank > from_rank
                {
                    violations.push(format!(
                        "{rel_str}: `{top}` (L{from_rank}) -> `crate::{sym}` (L{to_rank})"
                    ));
                }
                rest = &after[ident_len..];
            }
        }
    }
    assert!(
        violations.is_empty(),
        "upward domain imports in tiny-agent:\n{}",
        violations.join("\n")
    );
}
