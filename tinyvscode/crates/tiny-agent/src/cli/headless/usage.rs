//! Each CLI's usage lines as [`Report`]s: per request (what the context window holds now),
//! per turn, or for the whole conversation, plus the context window a CLI states.
//!
//! From real runs: Claude's `assistant` lines carry one API request's `usage` (repeated per
//! content block) and its `result` the turn's `modelUsage` with each model's `contextWindow`;
//! Codex's `turn.completed.usage` counts the whole thread (a second turn of `21,989` tokens
//! reported `43,888`); Antigravity's `step_update.usage` is one step with `input_tokens`
//! beside `cache_read_tokens`, its `result.usage` the whole conversation; `OpenCode`'s
//! `step_finish` is one step with its cache beside its input.
use super::{Event, Report, Scope, Usage};
use serde_json::Value;

pub(super) fn events(v: &Value, kind: &str) -> Vec<Event> {
    let count = |value: &Value| value.as_u64().unwrap_or(0);
    let report = |usage, scope, model: Option<&str>, id: Option<String>| {
        Event::Usage(Report {
            usage,
            scope,
            model: model.map(str::to_owned),
            id,
        })
    };
    match kind {
        // Claude: one API request of the main conversation; a subagent's requests fill its
        // own window.
        "assistant" if v["message"]["usage"].is_object() && v["parent_tool_use_id"].is_null() => {
            let m = &v["message"];
            let u = &m["usage"];
            let usage = split(
                count(&u["input_tokens"]),
                u["cache_read_input_tokens"].as_u64(),
                u["cache_creation_input_tokens"].as_u64(),
                count(&u["output_tokens"]),
            );
            let id = m["id"].as_str().map(str::to_owned);
            vec![report(usage, Scope::Request, m["model"].as_str(), id)]
        }
        // Claude: `modelUsage` sums every model the turn used, subagents included; `usage`
        // covers the main loop only (code.claude.com/docs/en/agent-sdk/cost-tracking).
        "result" if v["modelUsage"].is_object() => claude_result(v),
        "result" if v["usage"].is_object() => {
            let u = &v["usage"];
            // Claude names its fields in snake_case, Cursor in camelCase; both report the
            // cached part beside the rest of the prompt.
            let field = |snake: &str, camel: &str| u[snake].as_u64().or_else(|| u[camel].as_u64());
            let mut usage = split(
                field("input_tokens", "inputTokens").unwrap_or(0),
                field("cache_read_input_tokens", "cacheReadTokens"),
                field("cache_creation_input_tokens", "cacheWriteTokens"),
                field("output_tokens", "outputTokens").unwrap_or(0),
            );
            usage.cost_usd = v["total_cost_usd"].as_f64();
            vec![report(usage, Scope::Turn, None, None)]
        }
        "result" if v["result"]["usage"].is_object() => {
            let usage = antigravity(&v["result"]["usage"]);
            vec![report(usage, Scope::Session, None, None)]
        }
        "step_update" if v["step_update"]["usage"].is_object() => {
            let step = &v["step_update"];
            let id = step["step_index"].as_u64().map(|i| i.to_string());
            vec![report(
                antigravity(&step["usage"]),
                Scope::Request,
                None,
                id,
            )]
        }
        // OpenCode: one `step_finish` per model step, each with that step's tokens (the cached
        // part reported beside the rest) and cost; the turn adds the steps up.
        "step_finish" if v["part"]["tokens"].is_object() => {
            let t = &v["part"]["tokens"];
            let mut usage = split(
                count(&t["input"]),
                t["cache"]["read"].as_u64(),
                t["cache"]["write"].as_u64(),
                count(&t["output"]).saturating_add(count(&t["reasoning"])),
            );
            usage.cost_usd = v["part"]["cost"].as_f64();
            let id = v["part"]["id"].as_str().map(str::to_owned);
            vec![report(usage, Scope::Request, None, id)]
        }
        // Codex: OpenAI-style, `input_tokens` includes the cached part.
        "turn.completed" if v["usage"].is_object() => {
            let u = &v["usage"];
            let usage = Usage {
                input: count(&u["input_tokens"]),
                cached: u["cached_input_tokens"].as_u64(),
                cache_write: u["cache_write_input_tokens"].as_u64(),
                output: count(&u["output_tokens"]),
                cost_usd: None,
            };
            vec![report(usage, Scope::Session, None, None)]
        }
        _ => Vec::new(),
    }
}

/// A prompt reported in parts: what came after the cache, what was read from it and what was
/// written to it.
fn split(fresh: u64, read: Option<u64>, write: Option<u64>, output: u64) -> Usage {
    Usage {
        input: fresh
            .saturating_add(read.unwrap_or(0))
            .saturating_add(write.unwrap_or(0)),
        cached: read,
        cache_write: write,
        output,
        cost_usd: None,
    }
}

/// Antigravity's `input_tokens` leaves out `cache_read_tokens` (`2,282` beside `12,870`).
fn antigravity(u: &Value) -> Usage {
    let count = |value: &Value| value.as_u64().unwrap_or(0);
    split(
        count(&u["input_tokens"]),
        u["cache_read_tokens"].as_u64(),
        None,
        count(&u["output_tokens"]),
    )
}

fn claude_result(v: &Value) -> Vec<Event> {
    let count = |value: &Value| value.as_u64().unwrap_or(0);
    let Some(models) = v["modelUsage"].as_object() else {
        return Vec::new();
    };
    let mut total = None;
    let mut events = Vec::new();
    for (model, m) in models {
        let part = split(
            count(&m["inputTokens"]),
            m["cacheReadInputTokens"].as_u64(),
            m["cacheCreationInputTokens"].as_u64(),
            count(&m["outputTokens"]),
        );
        total = Some(total.map_or(part, |usage| usage + part));
        if let Some(size) = m["contextWindow"].as_u64().filter(|size| *size > 0) {
            events.push(Event::Window {
                model: model.clone(),
                size,
            });
        }
    }
    let Some(mut usage) = total else {
        return events;
    };
    usage.cost_usd = v["total_cost_usd"].as_f64();
    events.insert(
        0,
        Event::Usage(Report {
            usage,
            scope: Scope::Turn,
            model: None,
            id: None,
        }),
    );
    events
}
