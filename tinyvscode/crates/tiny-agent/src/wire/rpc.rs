//! JSON-RPC 2.0 messages as single lines over any reader and writer.
//!
//! Each message is one line of UTF-8 JSON. Writing uses `serde_json`'s compact form, which
//! escapes every newline inside strings, so a message never spans lines. Batches (JSON arrays)
//! are refused: MCP removed them in 2025-06-18.

use std::io::{self, BufRead, Read, Write};

use serde_json::{Map, Value, json};

/// Invalid JSON, or a line that is not UTF-8.
pub const PARSE_ERROR: i64 = -32700;
/// A request reached the service but execution failed.
pub const INTERNAL_ERROR: i64 = -32603;
/// JSON that is not a JSON-RPC 2.0 request, notification or response.
pub const INVALID_REQUEST: i64 = -32600;
/// No such method.
pub const METHOD_NOT_FOUND: i64 = -32601;
/// Parameters that do not fit the method or the tool's schema.
pub const INVALID_PARAMS: i64 = -32602;
/// The largest JSON-RPC line accepted from stdio or a socket (16 MiB).
pub const MAX_LINE_BYTES: usize = 16 << 20;
/// JSON-RPC method used to query or update session permission policy across ACP and Direct loops.
pub const PERMISSIONS_METHOD: &str = "_tinyeditor/session/permissions";

const NON_UTF8_SENTINEL: &str = "\u{fffd}not utf-8";
const TOO_LARGE_SENTINEL: &str = "\u{fffd}too large";

/// A JSON-RPC error object.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(INVALID_PARAMS, message)
    }
}

/// One message read from a line.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// A call that wants an answer. `id` is a string or a number.
    Request {
        id: Value,
        method: String,
        params: Option<Value>,
    },
    /// A call with no `id`; it gets no answer.
    Notification {
        method: String,
        params: Option<Value>,
    },
    /// An answer (`result` or `error`) to a request this side sent.
    Response(Value),
    /// A line that is not a valid message; answer it with [`error_response`] for `id`.
    Invalid { id: Value, error: RpcError },
}

/// Reads the next non-blank line, without its line ending, bounded to [`MAX_LINE_BYTES`].
/// `None` at the end of the input. A line that is not UTF-8 or exceeds [`MAX_LINE_BYTES`] is
/// replaced by a sentinel that [`parse`] reports as a JSON-RPC error while keeping framing
/// intact for subsequent lines.
pub fn read_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    read_line_bounded(reader, MAX_LINE_BYTES)
}

pub(crate) fn read_line_bounded(
    reader: &mut impl BufRead,
    max_bytes: usize,
) -> io::Result<Option<String>> {
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        let read = reader
            .by_ref()
            .take(max_bytes.saturating_add(1) as u64)
            .read_until(b'\n', &mut bytes)?;
        if read == 0 {
            return Ok(None);
        }
        let ended_with_newline = bytes.last() == Some(&b'\n');
        if bytes.len() > max_bytes && !ended_with_newline {
            drain_past_newline(reader)?;
            return Ok(Some(TOO_LARGE_SENTINEL.to_owned()));
        }
        while matches!(bytes.last(), Some(b'\n' | b'\r')) {
            bytes.pop();
        }
        if bytes.len() > max_bytes {
            return Ok(Some(TOO_LARGE_SENTINEL.to_owned()));
        }
        if bytes.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        return Ok(Some(match String::from_utf8(bytes) {
            Ok(line) => line,
            // U+FFFD makes the line fail to parse as a string; keep it invalid JSON for certain.
            Err(_) => NON_UTF8_SENTINEL.to_owned(),
        }));
    }
}

fn drain_past_newline(reader: &mut impl BufRead) -> io::Result<()> {
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            return Ok(());
        }
        if let Some(newline) = buf.iter().position(|&b| b == b'\n') {
            reader.consume(newline + 1);
            return Ok(());
        }
        let len = buf.len();
        reader.consume(len);
    }
}

/// Parses one line into a message.
pub fn parse(line: &str) -> Incoming {
    if line == TOO_LARGE_SENTINEL || line.len() > MAX_LINE_BYTES {
        return invalid(Value::Null, "message exceeds maximum size");
    }
    let value: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(err) => {
            return Incoming::Invalid {
                id: Value::Null,
                error: RpcError::new(PARSE_ERROR, format!("parse error: {err}")),
            };
        }
    };
    let Value::Object(mut object) = value else {
        return invalid(
            Value::Null,
            "a message must be one JSON object (batches are not supported)",
        );
    };
    let id = object.remove("id");
    let id_valid = matches!(id, None | Some(Value::String(_) | Value::Number(_)));
    let reply_id = if id_valid {
        id.clone().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return invalid(reply_id, "\"jsonrpc\" must be \"2.0\"");
    }
    if !id_valid {
        return invalid(Value::Null, "\"id\" must be a string or a number");
    }
    // `"params": null` is read as absent: some clients send it.
    let params = object.remove("params").filter(|p| !p.is_null());
    if matches!(params, Some(ref p) if !p.is_object() && !p.is_array()) {
        return invalid(reply_id, "\"params\" must be an object or an array");
    }
    match (object.remove("method"), id) {
        (Some(Value::String(method)), Some(id)) => Incoming::Request { id, method, params },
        (Some(Value::String(method)), None) => Incoming::Notification { method, params },
        (Some(_), _) => invalid(reply_id, "\"method\" must be a string"),
        (None, Some(id)) if object.contains_key("result") != object.contains_key("error") => {
            object.insert("id".into(), id);
            object.insert("jsonrpc".into(), "2.0".into());
            Incoming::Response(Value::Object(object))
        }
        (None, Some(_)) if object.contains_key("result") && object.contains_key("error") => {
            invalid(
                reply_id,
                "a response must contain either \"result\" or \"error\", never both",
            )
        }
        (None, _) => invalid(
            reply_id,
            "a message needs \"method\", or \"id\" with \"result\" or \"error\"",
        ),
    }
}

fn invalid(id: Value, message: &str) -> Incoming {
    Incoming::Invalid {
        id,
        error: RpcError::new(INVALID_REQUEST, message),
    }
}

/// A success response.
pub fn response(id: Value, result: Value) -> Value {
    let mut map = Map::new();
    map.insert("jsonrpc".into(), Value::String("2.0".into()));
    map.insert("id".into(), id);
    map.insert("result".into(), result);
    Value::Object(map)
}

/// An error response.
pub fn error_response(id: Value, error: &RpcError) -> Value {
    let mut map = Map::new();
    map.insert("jsonrpc".into(), Value::String("2.0".into()));
    map.insert("id".into(), id);
    map.insert(
        "error".into(),
        json!({ "code": error.code, "message": error.message }),
    );
    Value::Object(map)
}

/// Writes one message as one line and flushes.
pub fn write_message(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    let line = serde_json::to_string(message).map_err(io::Error::other)?;
    write_raw_line(writer, &line)
}

/// Writes an already-serialized single-line JSON frame plus `'\n'` and flushes without cloning `line`.
pub(crate) fn write_raw_line(writer: &mut impl Write, line: &str) -> io::Result<()> {
    writer.write_all(line.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// Recursively checks whether any JSON string key or value contains a non-empty `secret`.
pub(crate) fn contains_secret(value: &Value, secret: Option<&str>) -> bool {
    let Some(key) = secret.filter(|k| !k.is_empty()) else {
        return false;
    };
    contains_key_str(value, key)
}

fn contains_key_str(value: &Value, key: &str) -> bool {
    match value {
        Value::String(text) => text.contains(key),
        Value::Array(items) => items.iter().any(|item| contains_key_str(item, key)),
        Value::Object(fields) => fields
            .iter()
            .any(|(name, item)| name.contains(key) || contains_key_str(item, key)),
        _ => false,
    }
}

/// The `params` of a request as an object: absent is an empty object, anything else is `-32602`.
pub fn params_object(params: Option<&Value>) -> Result<Map<String, Value>, RpcError> {
    match params {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(object)) => Ok(object.clone()),
        Some(_) => Err(RpcError::invalid_params("params must be an object")),
    }
}
