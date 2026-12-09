//! `ACP` v1 `fs/*` callbacks (`fs/read_text_file`, `fs/write_text_file`) and launch argv splitting.

use std::path::Path;

use serde_json::{Map, Value, json};

use super::types::{FsAccess, relativize};
use crate::paths::check_relative;
use crate::rpc::{INVALID_PARAMS, RpcError};

fn checked_rel_path(map: &Map<String, Value>, root: &Path) -> Result<String, RpcError> {
    let raw = map
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, "`path` must be a non-empty string"))?;
    let rel = relativize(raw, root);
    check_relative(&rel).map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
    Ok(rel)
}

pub(super) fn serve_fs_read(
    map: &Map<String, Value>,
    root: &Path,
    fs: &mut dyn FsAccess,
) -> Result<Value, RpcError> {
    let rel = checked_rel_path(map, root)?;
    let line = map
        .get("line")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    let limit = map
        .get("limit")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    let content = fs
        .read_text_file(&rel, line, limit)
        .map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
    Ok(json!({ "content": content }))
}

pub(super) fn serve_fs_write(
    map: &Map<String, Value>,
    root: &Path,
    fs: &mut dyn FsAccess,
) -> Result<Value, RpcError> {
    let rel = checked_rel_path(map, root)?;
    let content = map
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, "`content` must be a string"))?;
    fs.write_text_file(&rel, content)
        .map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
    Ok(json!({}))
}

/// Splits a command line (`claude-agent-acp --flag "two words"`) into program and arguments.
pub(super) fn split_command(line: &str) -> Option<(String, Vec<String>)> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (None, '\'' | '"') => quote = Some(ch),
            (None | Some('"'), '\\') => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            (None, c) if c.is_whitespace() => {
                if !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    let mut iter = parts.into_iter();
    let program = iter.next()?;
    Some((program, iter.collect()))
}
