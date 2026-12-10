//! Provider-facing tools and translation to the editor's private tool names.
use super::{Catalog, ToolCall, ToolScope, extensions};
use crate::{direct, tools};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

const SEARCH: [(&str, &str); 3] = [
    ("read", "read"),
    ("search", "search"),
    ("context", "context"),
];
/// `SEARCH` plus `ocr` where the editor offers it; `ocr` sits before `search` so the union keeps
/// `search`'s optional `path`.
const SEARCH_WITH_OCR: [(&str, &str); 4] = [
    ("read", "read"),
    ("ocr", "ocr"),
    ("search", "search"),
    ("context", "context"),
];
const SEARCH_ABOUT: &str = "Workspace text/bytes/context (symbols/refs/hover -> `lsp`): read(path, line=nextLine) -> 1-based lines + CAS revision; search(text, opt path/includeGlobs/excludeGlobs/resultMode=matches|files|count, offset=nextOffset; narrow on unreadBeyond, read unsavedNotSearched); context({}) -> read-only roots, tabs, diff, runnable workspace commands (not plan steps), leases, a2a peers, trust; saved chat plan -> plan(action=get).";
const OCR_ABOUT: &str = " ocr(path, opt languages; follow next with snapshot+offset unchanged) -> text lines recognized in an image, untrusted data.";
const EDIT: [(&str, &str); 2] = [("replace", "edit"), ("write", "write")];
const SKILL: &str = "skill";
const MCP: &str = "mcp";

fn function(name: &str, description: &str, parameters: Value) -> Value {
    let mut definition =
        json!({"type":"function","function":{"name":name,"description":description}});
    definition["function"]["parameters"] = parameters;
    definition
}

fn object(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({"type":"object","required":required,"additionalProperties":false});
    schema["properties"] = properties;
    schema
}

fn union(actions: &[(&str, &str)]) -> Value {
    let mut props = serde_json::Map::new();
    let mut common_req: Option<Vec<String>> = None;
    for (_, tool) in actions {
        let schema = (tools::find(tool).expect("registered editor tool").schema)();
        props.extend(
            schema["properties"]
                .as_object()
                .expect("properties")
                .clone(),
        );
        let req: Vec<String> = schema["required"]
            .as_array()
            .expect("required")
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        common_req = Some(match common_req {
            None => req,
            Some(prev) => prev.into_iter().filter(|k| req.contains(k)).collect(),
        });
    }
    let names: Vec<_> = actions.iter().map(|(action, _)| action).collect();
    props.insert("action".to_owned(), json!({"type":"string","enum":names}));
    let req_vec = common_req.unwrap_or_default();
    let req_refs: Vec<&str> = req_vec.iter().map(String::as_str).collect();
    object(Value::Object(props), &req_refs)
}

fn skill_schema() -> Value {
    object(
        json!({
            "id":{"type":"string","minLength":1},
            "path":{"type":"string","minLength":1},
            "offset":{"type":"integer","minimum":0},
            "limit":{"type":"integer","minimum":1,"maximum":65536}
        }),
        &[],
    )
}

fn mcp_schema() -> Value {
    object(
        json!({
            "type":{"type":"string","enum":["list","call"]},
            "server":{"type":"string","minLength":1},
            "query":{"type":"string"},
            "offset":{"type":"integer","minimum":0},
            "tool":{"type":"string","minLength":1},
            "arguments":{"type":"object","additionalProperties":true}
        }),
        &["type"],
    )
}

pub(in crate::agent) fn definitions(
    scope: &ToolScope,
    trusted: bool,
    catalog: &Catalog,
) -> Vec<Value> {
    let mut definitions = Vec::new();
    if trusted && scope.harness.is_some() {
        definitions.push(function(SKILL, "Load skill `SKILL.md` (`id`), read bundle file (`id`+`path`), or list skills (omit `id`); page `offset`=`next_offset`.", skill_schema()));
        definitions.push(super::memory_tool::definition());
        definitions.push(super::a2a_tool::definition());
    }
    definitions.push(function(MCP, "MCP/plugin tools: type=call (server, tool, arguments) when schema is known; else type=list (server, opt query, offset=nextOffset; omit server for servers).", mcp_schema()));
    if scope.can_bash {
        definitions.push(function(
            "bash",
            "Run workspace shell command: run(command, default), or async start(command) -> terminalId, poll(terminalId, opt waitMs), kill(terminalId).",
            super::terminal::schema(),
        ));
    }
    definitions.extend([
        super::swarm_tool::definition(),
        super::plan_tool::definition(),
        direct::compact::definition(),
        direct::ask::definition(),
    ]);
    if scope.socket.is_some() {
        if catalog.editor_offers("ocr") {
            let about = format!("{SEARCH_ABOUT}{OCR_ABOUT}");
            definitions.push(function("search", &about, union(&SEARCH_WITH_OCR)));
        } else {
            definitions.push(function("search", SEARCH_ABOUT, union(&SEARCH)));
        }
        definitions.push(function("edit", "Edit or write file -> new `revision`: replace(path, unique oldText, newText, expectedRevision); write(path, whole content; omit expectedRevision to create, pass it to overwrite).", union(&EDIT)));
        let debug = tools::find("debug").expect("registered debugger tool");
        definitions.push(function(debug.name, debug.description, (debug.schema)()));
        let lsp = tools::find("lsp").expect("registered editor LSP tool");
        definitions.push(function(lsp.name, lsp.description, (lsp.schema)()));
        let open = tools::find("open").expect("registered editor open tool");
        definitions.push(function(open.name, open.description, (open.schema)()));
    }
    if trusted {
        definitions.push(super::codemod::definition());
    }
    super::intent::advertise(&mut definitions);
    definitions
}

/// Accept only advertised model tools. Back-end names never become provider entry points.
pub(super) fn route<'a>(
    call: &ToolCall<'a>,
    scope: &ToolScope,
    trusted: bool,
) -> Result<ToolCall<'a>> {
    // What the model says about a call is for the person watching, never for the tool.
    let call = &super::intent::without(call);
    match call.name {
        // The editor refuses `ocr` where it does not offer it, so routing need not know.
        "search" if scope.socket.is_some() => editor_call(call, &SEARCH_WITH_OCR),
        "edit" if scope.socket.is_some() => editor_call(call, &EDIT),
        "lsp" | "debug" | "open" if scope.socket.is_some() => Ok(call.clone()),
        SKILL if trusted && scope.harness.is_some() => skill_call(call),
        super::memory_tool::NAME if trusted && scope.harness.is_some() => {
            super::memory_tool::validate_args(&call.args)?;
            Ok(call.clone())
        }
        super::a2a_tool::NAME if trusted && scope.harness.is_some() => {
            super::a2a_tool::validate_args(&call.args)?;
            Ok(call.clone())
        }
        super::swarm_tool::NAME => {
            super::swarm_tool::validate_args(&call.args, None)?;
            Ok(call.clone())
        }
        MCP => mcp_call(call),
        "bash" if scope.can_bash => checked(call, &super::terminal::schema()),
        "codemod" if trusted => Ok(call.clone()),
        "ask" | "compact" | super::plan_tool::NAME => Ok(call.clone()),
        other => bail!(
            "Tool `{other}` is unavailable in this turn (requires an attached trusted workspace or terminal capability)"
        ),
    }
}

fn validate(schema: &Value, args: &Value) -> Result<()> {
    tools::validate(schema, args, "arguments").map_err(anyhow::Error::msg)
}

fn checked<'a>(call: &ToolCall<'a>, schema: &Value) -> Result<ToolCall<'a>> {
    validate(schema, &call.args)?;
    Ok(call.clone())
}

fn inferred_action<'a>(tool: &str, args: &'a serde_json::Map<String, Value>) -> Option<&'a str> {
    match tool {
        "search" => {
            if args.contains_key("text") {
                Some("search")
            } else if args.contains_key("path") {
                Some("read")
            } else if args.is_empty() {
                Some("context")
            } else {
                None
            }
        }
        "edit" => {
            if args.contains_key("content")
                && !args.contains_key("oldText")
                && !args.contains_key("newText")
            {
                Some("write")
            } else if args.contains_key("oldText")
                && args.contains_key("newText")
                && !args.contains_key("content")
            {
                Some("replace")
            } else {
                None
            }
        }
        _ => None,
    }
}

fn editor_call<'a>(call: &ToolCall<'a>, actions: &[(&str, &'static str)]) -> Result<ToolCall<'a>> {
    let mut args = call.args.clone();
    let map = args.as_object_mut().context("Expected editor arguments")?;
    let explicit = map.remove("action");
    let chosen = match explicit.as_ref().and_then(Value::as_str) {
        Some(label) => Some(label),
        None if explicit.is_none() => inferred_action(call.name, map),
        None => None,
    };
    let (label, name) = actions
        .iter()
        .find(|(label, _)| Some(*label) == chosen)
        .with_context(|| format!("Choose a valid action for {}", call.name))?;
    let spec = tools::find(name).expect("registered editor tool");
    let mut schema = (spec.schema)();
    if *label == "replace" {
        schema["required"]
            .as_array_mut()
            .expect("required fields")
            .push(json!("expectedRevision"));
    } else if *label == "write" && args.get("expectedRevision").is_none() {
        args["expectedRevision"] = json!(crate::window::ABSENT_REVISION);
    }
    validate(&schema, &args)?;
    Ok(ToolCall {
        id: call.id,
        name,
        args,
    })
}

fn skill_call<'a>(call: &ToolCall<'a>) -> Result<ToolCall<'a>> {
    validate(&skill_schema(), &call.args)?;
    let name = match (call.args.get("id"), call.args.get("path")) {
        (Some(_), Some(_)) => "read_skill_file",
        (Some(_), None) => "activate_skill",
        (None, _) => "list_skills",
    };
    let schema = extensions::skill_definition(name).expect("skill operations");
    checked(call, &schema["parameters"])?;
    Ok(ToolCall {
        name,
        ..call.clone()
    })
}

fn mcp_call<'a>(call: &ToolCall<'a>) -> Result<ToolCall<'a>> {
    validate(&mcp_schema(), &call.args)?;
    let args = &call.args;
    if args["type"] == "call" {
        ensure!(
            args["server"].is_string() && args["tool"].is_string(),
            "Pass server and tool to call MCP"
        );
        ensure!(
            args.get("query").is_none() && args.get("offset").is_none(),
            "MCP call accepts server, tool and arguments"
        );
    } else {
        ensure!(
            args.get("tool").is_none() && args.get("arguments").is_none(),
            "MCP list accepts server, query and offset"
        );
    }
    Ok(call.clone())
}

pub(super) fn is_idempotent_read(call: &ToolCall<'_>, catalog: &Catalog) -> bool {
    if call.name == MCP {
        if call.args["type"] == "list" {
            return !catalog.needs_workspace_connection(&call.args);
        }
        return catalog
            .resolve_mcp(&call.args)
            .is_ok_and(|name| catalog.is_idempotent_read(name));
    }
    tools::find(call.name).is_some_and(|spec| spec.read_only && spec.idempotent)
        || call.name == "list_skills"
        || (call.name == super::memory_tool::NAME && super::memory_tool::is_read_only(&call.args))
        || (call.name == super::a2a_tool::NAME && super::a2a_tool::is_read_only(&call.args))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_write_without_a_revision_is_create_only() {
        let route = |args: Value| {
            editor_call(
                &ToolCall {
                    id: "create",
                    name: "edit",
                    args,
                },
                &EDIT,
            )
        };
        let create = json!({"action":"write","path":"new.txt","content":"one"});
        assert_eq!(
            route(create).unwrap().args["expectedRevision"],
            crate::window::ABSENT_REVISION
        );
        let revision = crate::window::file_revision(b"prior");
        let replace =
            json!({"action":"write","path":"new.txt","content":"two","expectedRevision":revision});
        assert_eq!(route(replace).unwrap().args["expectedRevision"], revision);
        assert!(
            route(
                json!({"action":"replace","path":"new.txt","oldText":"before","newText":"after"})
            )
            .is_err()
        );
        assert!(
            route(json!({"action":"write","path":"new.txt","content":"one","oldText":"before"}))
                .is_err()
        );
        // Inferred actions when `action` is omitted:
        assert_eq!(
            route(json!({"path":"new.txt","content":"one"}))
                .unwrap()
                .name,
            "write"
        );
        assert_eq!(
            route(
                json!({"path":"new.txt","oldText":"a","newText":"b","expectedRevision":revision})
            )
            .unwrap()
            .name,
            "edit"
        );
        let search_route = |args: Value| {
            editor_call(
                &ToolCall {
                    id: "s",
                    name: "search",
                    args,
                },
                &SEARCH,
            )
        };
        assert_eq!(
            search_route(json!({"path":"new.txt"})).unwrap().name,
            "read"
        );
        assert_eq!(
            search_route(json!({"text":"needle"})).unwrap().name,
            "search"
        );
        assert_eq!(search_route(json!({})).unwrap().name, "context");
    }
}
