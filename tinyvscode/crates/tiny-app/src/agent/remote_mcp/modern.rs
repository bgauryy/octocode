//! Modern HTTP binds the request's metadata and annotated primitive arguments to headers.
use super::{LIMIT, option};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub(super) fn version(message: &Value) -> Option<&str> {
    message["params"]["_meta"][tiny_agent::mcp::version::VERSION].as_str()
}
fn encode(value: &str) -> String {
    if value.trim() == value
        && value.bytes().all(|b| matches!(b, 0x20..=0x7e))
        && !(value.starts_with("=?base64?") && value.ends_with("?="))
    {
        value.to_owned()
    } else {
        format!("=?base64?{}?=", STANDARD.encode(value.as_bytes()))
    }
}

#[derive(Default)]
pub(super) struct Mirror {
    tools: HashMap<String, Vec<Param>>,
    bytes: usize,
}
struct Param {
    name: String,
    path: Vec<String>,
    kind: String,
}

impl Mirror {
    pub(super) fn headers(&self, msg: &Value, version: &str, config: &mut String) -> Result<()> {
        let method = msg["method"].as_str().context("Missing MCP method")?;
        option(
            config,
            "header",
            &format!("MCP-Protocol-Version: {version}"),
        )?;
        option(config, "header", &format!("Mcp-Method: {method}"))?;
        let key = match method {
            "tools/call" | "prompts/get" => "name",
            "resources/read" => "uri",
            _ => return Ok(()),
        };
        let name = msg["params"][key]
            .as_str()
            .context("Missing MCP name or URI")?;
        option(config, "header", &format!("Mcp-Name: {}", encode(name)))?;
        if method == "tools/call"
            && let Some(params) = self.tools.get(name)
        {
            for p in params {
                let mut v = &msg["params"]["arguments"];
                for key in &p.path {
                    v = &v[key];
                }
                if v.is_null() {
                    continue;
                }
                let value = match p.kind.as_str() {
                    "string" => v.as_str().context("Invalid MCP header string")?.to_owned(),
                    "boolean" => v
                        .as_bool()
                        .context("Invalid MCP header boolean")?
                        .to_string(),
                    "integer" => v
                        .as_i64()
                        .filter(|n| n.unsigned_abs() <= 9_007_199_254_740_991)
                        .context("Invalid MCP header integer")?
                        .to_string(),
                    _ => bail!("Unexpected MCP header type"),
                };
                let encoded = encode(&value);
                // curl uses a semicolon for an explicitly empty header.
                let line = if encoded.is_empty() {
                    format!("Mcp-Param-{};", p.name)
                } else {
                    format!("Mcp-Param-{}: {encoded}", p.name)
                };
                option(config, "header", &line)?;
            }
        }
        Ok(())
    }

    pub(super) fn catalog(&mut self, msg: &Value, replies: &mut [Value]) -> Result<()> {
        for response in replies
            .iter_mut()
            .filter(|r| r["id"] == msg["id"] && r.get("result").is_some())
        {
            let Some(tools) = response["result"]["tools"].as_array_mut() else {
                continue;
            };
            if !msg["params"]["cursor"].is_string() {
                self.tools.clear();
                self.bytes = 0;
            }
            let mut valid = Vec::new();
            for tool in std::mem::take(tools) {
                let mut params = Vec::new();
                if schema(
                    &tool["inputSchema"],
                    &mut Vec::new(),
                    &mut params,
                    &mut HashSet::new(),
                )
                .is_err()
                {
                    continue;
                }
                if !params.is_empty() {
                    let name = tool["name"].as_str().context("Missing MCP tool name")?;
                    self.bytes += tool.to_string().len();
                    ensure!(
                        self.bytes <= LIMIT,
                        "MCP header catalog exceeds its byte limit"
                    );
                    self.tools.insert(name.to_owned(), params);
                }
                valid.push(tool);
            }
            *tools = valid;
        }
        Ok(())
    }
}

fn contains_annotation(v: &Value) -> bool {
    match v {
        Value::Object(map) => {
            map.contains_key("x-mcp-header") || map.values().any(contains_annotation)
        }
        Value::Array(list) => list.iter().any(contains_annotation),
        _ => false,
    }
}
fn schema(
    v: &Value,
    path: &mut Vec<String>,
    params: &mut Vec<Param>,
    names: &mut HashSet<String>,
) -> Result<()> {
    let Some(map) = v.as_object() else {
        return Ok(());
    };
    if let Some(name) = map.get("x-mcp-header") {
        let name = name.as_str().context("Invalid header")?;
        ensure!(
            !path.is_empty()
                && !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
                && names.insert(name.to_ascii_lowercase()),
            "Invalid header name"
        );
        let kind = v["type"].as_str().context("Missing primitive type")?;
        ensure!(
            matches!(kind, "string" | "integer" | "boolean"),
            "Invalid header type"
        );
        params.push(Param {
            name: name.to_owned(),
            path: path.clone(),
            kind: kind.to_owned(),
        });
    }
    for (key, child) in map {
        if key == "properties" {
            let fields = child.as_object().context("Invalid properties")?;
            for (name, value) in fields {
                path.push(name.clone());
                schema(value, path, params, names)?;
                path.pop();
            }
        } else if key != "x-mcp-header" {
            ensure!(!contains_annotation(child), "Unreachable header annotation");
        }
    }
    Ok(())
}

pub(super) fn http_failure(status: u16, body: &str, msg: &Value) -> Result<Vec<Value>> {
    let Some(id) = msg.get("id") else {
        bail!("MCP server returned HTTP {status}")
    };
    let error = serde_json::from_str::<Value>(body).ok().filter(|v| {
        v["jsonrpc"] == "2.0" && (v.get("id").is_none() || v["id"].is_null() || v["id"] == *id)
    });
    let code = error.as_ref().and_then(|v| v["error"]["code"].as_i64());
    let discover = msg["method"] == "server/discover";
    if (status == 400 && code.is_some_and(|c| (-32022..=-32020).contains(&c)))
        || (discover && status == 404 && code == Some(-32601))
    {
        let mut frame = error.expect("matched error");
        frame["id"] = id.clone();
        return Ok(vec![frame]);
    }
    if discover && status == 400 {
        return Ok(vec![
            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Legacy initialization required"}}),
        ]);
    }
    Ok(vec![
        json!({"jsonrpc":"2.0","id":id,"error":{"code":tiny_agent::mcp::version::HTTP_TRANSPORT_ERROR,"message":format!("MCP server returned HTTP {status}"),"data":{"httpStatus":status}}}),
    ])
}

#[cfg(test)]
mod tests;
