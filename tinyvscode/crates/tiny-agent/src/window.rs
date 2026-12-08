//! The window side of the tools: the trait the app implements, and the plain data it receives.
//!
//! Every path reaching the trait has passed [`crate::paths::check_relative`] and is relative to
//! the window's root; the implementer still confines it through the app's `fileops`. An `Err`
//! becomes a tool result with `isError: true` whose text is the error's message, so the message
//! should tell the agent what to do next.
//!
//! Every method also gets a [`CallContext`]: which tool runs and, when known, which agent client
//! sent the call. The app shows the client as the source of notifications and Activity rows.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

/// Precondition for a write that may only create a file. Content revisions always contain a colon.
pub const ABSENT_REVISION: &str = "absent";

/// Computes a compact compare-and-swap revision token (`<hex_len>:<fnv1a64>`) for `bytes`.
pub fn file_revision(bytes: &[u8]) -> String {
    format!("{:x}:{:016x}", bytes.len(), crate::socket::fnv1a64(bytes))
}

/// Verifies an optional `expected` revision token against `actual` (`file_revision` of current bytes).
pub fn check_revision(actual: &str, expected: Option<&str>, path: &str) -> Result<()> {
    if let Some(exp) = expected
        && exp != actual
    {
        bail!(
            "revision mismatch on `{path}`: expected `{exp}`, current is `{actual}`. Read `{path}` again before editing"
        );
    }
    Ok(())
}

/// Cooperative cancellation token shared between the MCP transport and an in-flight tool call.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl PartialEq for CancelToken {
    fn eq(&self, other: &Self) -> bool {
        self.is_cancelled() == other.is_cancelled()
    }
}

impl Eq for CancelToken {}

impl CancelToken {
    /// Creates an active, uncancelled token.
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    /// Signals cancellation to every holder of this token.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether cancellation has been signalled.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Underlying atomic flag for direct worker polling without indirection.
    pub fn as_atomic(&self) -> &AtomicBool {
        &self.0
    }
}

/// The `_meta` key under which the proxy forwards the client it learned from `initialize`.
pub const CLIENT_META_KEY: &str = "tinyeditor/client";

/// The agent client as it named itself in `initialize` (`clientInfo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInfo {
    pub name: String,
    pub version: Option<String>,
}

impl ClientInfo {
    /// Reads `{ "name": .., "version": .. }`; `None` without a non-empty `name`.
    pub fn from_value(value: &Value) -> Option<Self> {
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())?;
        let version = value
            .get("version")
            .and_then(Value::as_str)
            .map(str::to_owned);
        Some(Self {
            name: name.to_owned(),
            version,
        })
    }

    /// The same shape [`ClientInfo::from_value`] reads.
    pub fn to_value(&self) -> Value {
        json!({ "name": self.name, "version": self.version })
    }

    /// The client a `tools/call` carries in `params._meta`, put there by the proxy.
    pub fn from_call_meta(params: &Map<String, Value>) -> Option<Self> {
        params
            .get("_meta")
            .and_then(|meta| meta.get(CLIENT_META_KEY))
            .and_then(Self::from_value)
    }
}

/// What every [`Window`] method learns about the call besides its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallContext {
    /// The tool's name, from [`crate::tools::TOOLS`].
    pub tool: &'static str,
    /// The agent client, when an `initialize` named it; `None` otherwise.
    pub client: Option<ClientInfo>,
    /// Signalled when the client cancels this request or disconnects mid-call.
    pub cancel: CancelToken,
}

impl CallContext {
    /// Builds a context with an uncancelled token.
    pub fn new(tool: &'static str, client: Option<ClientInfo>) -> Self {
        Self {
            tool,
            client,
            cancel: CancelToken::new(),
        }
    }

    /// Whether the caller cancelled or disconnected while this call ran.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

/// Query arguments for the read-only `diagnostics` tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticsQuery {
    pub path: Option<String>,
    pub severity: Option<String>,
    pub offset: usize,
    pub limit: usize,
    pub wait_for_diagnostics_ms: u64,
}

/// Sub-operation of the read-only `lsp` tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LspAction {
    Symbols,
    Definition,
    Hover,
    References,
    DocumentSymbols,
}

/// Query arguments for the read-only `lsp` tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspQuery {
    pub action: LspAction,
    pub query: Option<String>,
    pub path: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub limit: usize,
}

/// Query arguments for the read-only `wasm_eval` tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmEvalQuery {
    pub wasm_base64: Option<String>,
    pub wasm_path: Option<String>,
    pub input_json: String,
}

/// What the app does for each tool. Calls come from a connection thread; an implementer that
/// needs the UI thread sends the request there with a reply channel and fails closed when no
/// answer comes.
pub trait Window {
    /// The file's text as the editor holds it when the file is open in a tab, else as on disk.
    /// `line` is 1-based (absent: 1); `limit` is a number of lines (absent: to the end).
    /// [`ReadResult::from_text`] does the slicing.
    fn read(
        &mut self,
        call: &CallContext,
        path: &str,
        line: Option<usize>,
        limit: Option<usize>,
    ) -> Result<ReadResult>;

    /// Every match of the query, in a stable order, with unsaved tab text searched in memory in
    /// place of those files on disk. `unread_beyond` is true when the engine stopped at its limit.
    /// Paging is done here from the kept result, so this runs once per query.
    fn search(&mut self, call: &CallContext, query: &SearchQuery) -> Result<SearchResult>;

    /// Applies `edit` with [`Edit::apply`] to the file's current text (the open tab's, else the
    /// disk's) and saves, in one step on the owner of that text.
    fn edit(&mut self, call: &CallContext, path: &str, edit: &Edit) -> Result<String>;

    /// Creates or replaces the whole file, creating missing parent folders inside the root.
    /// Refuses to overwrite an open tab with unsaved user edits unless `expected_revision` matches.
    fn write(
        &mut self,
        call: &CallContext,
        path: &str,
        content: &str,
        expected_revision: Option<&str>,
    ) -> Result<String>;

    /// Root, open tabs, the tab on show, the selected change and restricted mode, as JSON.
    fn context(&mut self, call: &CallContext) -> Result<Value>;

    /// Shows the file (at `line`, 1-based) or, with `diff`, its diff, without taking the keyboard.
    fn open(
        &mut self,
        call: &CallContext,
        path: &str,
        line: Option<usize>,
        diff: bool,
    ) -> Result<String>;

    /// Posts a notification and waits for the user: `Some(button id)` or `None` when dismissed.
    fn notify(&mut self, call: &CallContext, notice: &Notice) -> Result<Option<String>>;

    /// Current language-server and plugin diagnostics in this workspace, paged.
    fn diagnostics(&mut self, _call: &CallContext, _query: &DiagnosticsQuery) -> Result<Value> {
        Ok(json!({ "diagnostics": [], "total": 0, "serverStatus": "none" }))
    }

    /// Read-only workspace symbols or headless LSP `definition` / `hover` / `references` / `documentSymbols`
    /// without stealing focus.
    fn lsp(&mut self, _call: &CallContext, _query: &LspQuery) -> Result<Value> {
        Ok(json!({ "items": [], "serverStatus": "none" }))
    }

    /// Evaluates a pure WebAssembly module in a sandboxed runtime with no host imports.
    fn wasm_eval(&mut self, _call: &CallContext, _query: &WasmEvalQuery) -> Result<Value> {
        bail!("wasm_eval is not available in this window")
    }

    /// Dynamic `MCP` tools contributed by enabled plugins (`plugin__<id>__<tool>`).
    fn plugin_tools(&self) -> Vec<crate::plugin_tools::DynamicToolSpec> {
        Vec::new()
    }

    /// Executes a dynamic plugin `MCP` tool (`plugin__<plugin_id>__<tool_name>`).
    fn plugin_tool(
        &mut self,
        _call: &CallContext,
        plugin_id: &str,
        tool_name: &str,
        _arguments: &Map<String, Value>,
    ) -> Result<Value> {
        bail!("plugin `{plugin_id}` tool `{tool_name}` is not available in this window")
    }
}

/// The answer to `read`.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadResult {
    /// The requested lines, each with its line ending as in the file.
    pub text: String,
    /// Lines in the whole file.
    pub total_lines: usize,
    /// `Some(true)` when the text comes from a tab with unsaved edits, `Some(false)` when it is
    /// the saved text, `None` when the editor state is unknown.
    pub unsaved: Option<bool>,
    /// Compare-and-swap revision token of the full file text (`<hex_len>:<fnv1a64>`).
    pub revision: String,
}

impl ReadResult {
    /// Slices `full` to `limit` lines from the 1-based `line` in one pass without
    /// allocating a vector of every line in the file.
    pub fn from_text(
        full: &str,
        line: Option<usize>,
        limit: Option<usize>,
        unsaved: Option<bool>,
    ) -> Self {
        let revision = file_revision(full.as_bytes());
        let start = line.unwrap_or(1).saturating_sub(1);
        let end = limit.map(|n| start.saturating_add(n));
        let mut text = String::new();
        let mut total_lines = 0usize;
        for (index, part) in full.split_inclusive('\n').enumerate() {
            total_lines = index + 1;
            if index >= start && end.is_none_or(|end| index < end) {
                text.push_str(part);
            }
        }
        Self {
            text,
            total_lines,
            unsaved,
            revision,
        }
    }
}

/// A search as the agent asked it, without its paging. Two calls with equal queries page the same
/// kept result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    /// A file or folder, relative to the root, to search in; absent is the whole root.
    pub path: Option<String>,
    pub regex: bool,
    pub whole_word: bool,
    pub match_case: bool,
}

/// One match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    pub path: String,
    /// 1-based.
    pub line: usize,
    pub text: String,
}

/// The full result of one search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchResult {
    pub matches: Vec<SearchMatch>,
    /// The engine stopped at its limit; matches past it were not read.
    pub unread_beyond: bool,
    /// Open tabs (paths relative to the root) whose unsaved text was not searched: their disk
    /// text was. Empty when every unsaved tab was searched in memory.
    pub not_searched: Vec<String>,
}

/// The `edit` request: replace the one occurrence of `old_text` with `new_text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// Never empty.
    pub old_text: String,
    pub new_text: String,
    /// Optional compare-and-swap revision token returned by `read`.
    pub expected_revision: Option<String>,
}

impl Edit {
    /// The new text, when `old_text` occurs exactly once in `current`. Otherwise an error stating
    /// the count; overlapping occurrences count, since each would be a different edit.
    pub fn apply(&self, current: &str) -> Result<String> {
        let count = count_occurrences(current, &self.old_text);
        match count {
            1 => Ok(current.replacen(&self.old_text, &self.new_text, 1)),
            0 => bail!(
                "oldText occurs 0 times in the file; it must occur exactly once. Read the file again and copy the text exactly"
            ),
            n => bail!(
                "oldText occurs {n} times in the file; it must occur exactly once. Include more surrounding lines"
            ),
        }
    }
}

/// Occurrences of `needle` in `haystack`, overlapping ones included. An empty needle counts as 0.
pub fn count_occurrences(haystack: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    let mut count = 0;
    let mut from = 0;
    while let Some(at) = haystack[from..].find(needle) {
        count += 1;
        let start = from + at;
        // Step one character, not one byte, to stay on a char boundary.
        from = start + haystack[start..].chars().next().map_or(1, char::len_utf8);
    }
    count
}

/// The `notify` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: Option<String>,
    /// Ids are unique, not empty and never [`DISMISSED`].
    pub buttons: Vec<Button>,
}

/// A notification button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    pub id: String,
    pub label: String,
}

/// What `notify` returns when the user closed the notification without choosing.
pub const DISMISSED: &str = "dismissed";
