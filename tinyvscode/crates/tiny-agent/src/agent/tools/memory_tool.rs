//! Direct `memory` tool over [`crate::memory::RepoMemoryStore`] (chunked hybrid BM25+vector search
//! and live `path:line` citation verification).

use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::{State, ToolScope, connector, ensure_active};
use crate::memory::{MemoryKind, RepoMemoryStore, SearchInput, UpsertInput};
use crate::tools::validate;

pub(in crate::agent) const NAME: &str = "memory";

pub(in crate::agent) fn schema() -> Value {
    json!({
        "type": "object",
        "required": ["action"],
        "additionalProperties": false,
        "properties": {
            "action": {
                "type": "string",
                "enum": ["search", "upsert", "delete", "list"]
            },
            "id": { "type": "string", "minLength": 1 },
            "kind": {
                "type": "string",
                "enum": ["architecture", "convention", "invariant", "pitfall", "workflow", "decision"]
            },
            "topic": { "type": "string", "minLength": 1 },
            "fact": { "type": "string", "minLength": 1 },
            "citations": {
                "type": "array",
                "items": { "type": "string", "minLength": 1 }
            },
            "query": { "type": "string", "minLength": 1 },
            "path": { "type": "string", "minLength": 1 },
            "offset": { "type": "integer", "minimum": 0 },
            "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
        }
    })
}

pub(in crate::agent) fn definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": NAME,
            "description": "Durable repo memory (transient peer mail -> `a2a`): search(query, opt kind/path/limit; verify/update citationStatus=stale), upsert(id, kind, topic, fact, path:line citations; no secrets), delete(id), or list(opt kind/offset/limit).",
            "parameters": schema()
        }
    })
}

pub(in crate::agent) fn is_read_only(args: &Value) -> bool {
    matches!(args["action"].as_str(), Some("search" | "list"))
}

fn parse_kind(raw: Option<&Value>) -> Result<Option<MemoryKind>> {
    let Some(val) = raw else {
        return Ok(None);
    };
    let s = val.as_str().context("`kind` must be a string")?;
    serde_json::from_value(Value::String(s.to_owned()))
        .context("Unsupported memory `kind`")
        .map(Some)
}

pub(in crate::agent) fn validate_args(args: &Value) -> Result<()> {
    validate(&schema(), args, "arguments").map_err(anyhow::Error::msg)?;
    match args["action"].as_str() {
        Some("search") => ensure!(
            args["query"].is_string(),
            "`memory` search requires `query`"
        ),
        Some("upsert") => {
            ensure!(
                args["id"].is_string()
                    && args["kind"].is_string()
                    && args["topic"].is_string()
                    && args["fact"].is_string(),
                "`memory` upsert requires `id`, `kind`, `topic`, and `fact`"
            );
        }
        Some("delete") => ensure!(args["id"].is_string(), "`memory` delete requires `id`"),
        Some("list") => {}
        _ => bail!("Choose a valid `memory` action"),
    }
    Ok(())
}

pub(in crate::agent) fn execute(
    scope: &ToolScope,
    connection: &mut Option<std::io::BufReader<crate::LocalStream>>,
    args: &Value,
    secret: Option<&str>,
    state: &Mutex<State>,
) -> Result<Value> {
    ensure_active(state)?;
    validate_args(args)?;
    ensure!(
        connector::trusted_workspace(scope, connection, state)?,
        "Repository memory requires a matching trusted workspace"
    );
    let home = &scope
        .harness
        .as_ref()
        .context("Missing personal harness home for repository memory")?
        .personal_home;
    let store = RepoMemoryStore::open(home, Path::new(&scope.cwd))?;
    let kind = parse_kind(args.get("kind"))?;

    let payload = match args["action"].as_str().unwrap_or_default() {
        "search" => {
            let query = args["query"].as_str().context("Missing `query`")?;
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(8);
            store.search(&SearchInput {
                query,
                kind,
                path: args.get("path").and_then(Value::as_str),
                limit,
            })?
        }
        "upsert" => {
            let citations: Vec<String> = args
                .get("citations")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            store.upsert(&UpsertInput {
                id: args["id"].as_str().context("Missing `id`")?,
                kind: kind.context("Missing `kind`")?,
                topic: args["topic"].as_str().context("Missing `topic`")?,
                fact: args["fact"].as_str().context("Missing `fact`")?,
                citations: &citations,
                secret,
            })?
        }
        "delete" => store.delete(args["id"].as_str().context("Missing `id`")?)?,
        "list" => {
            let offset = args
                .get("offset")
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(20);
            store.list(kind, offset, limit)?
        }
        other => bail!("Unsupported memory action `{other}`"),
    };
    Ok(json!({ "content": [{ "type": "text", "text": payload.to_string() }] }))
}
