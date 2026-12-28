//! `schema` and the input section of `<tool> --help`, served from the
//! embedded CLI presentation (`octocode-config` emits it from the same core
//! Zod contract MCP uses). Only runtime availability is joined here: the
//! catalog lists enabled tools, and per-tool views carry `availability` and
//! `run`. An agent reads each view as text, every schema in it as the
//! compact signature the presentation stores ([`text`]); `--json`
//! prints the machine form these functions build.
mod grammar;
mod output;
pub(super) mod text;
use super::ToolPackage;
use grammar::grammar_instruction;
use output::output_view;
pub(super) use output::{output_of, result_schema};
use serde_json::{Value, json};

/// A usage error (exit 2) or an execution error (exit 5).
#[derive(Debug)]
pub(super) struct SchemaError {
    pub message: String,
    pub exit: u8,
}

fn usage(message: impl Into<String>) -> SchemaError {
    SchemaError {
        message: message.into(),
        exit: 2,
    }
}

fn presentation() -> Result<&'static Value, SchemaError> {
    octocode_runtime_base::contracts::cli_presentation().map_err(|error| SchemaError {
        message: format!("Embedded CLI presentation is invalid: {error}"),
        exit: 5,
    })
}

fn tools(presentation: &Value) -> impl Iterator<Item = &Value> {
    presentation["tools"].as_array().into_iter().flatten()
}

/// The `tools[]` entry named `name` of a presentation or a machine catalog.
pub(in crate::cli) fn tool_entry<'a>(document: &'a Value, name: &str) -> Option<&'a Value> {
    tools(document).find(|tool| tool["name"] == name)
}

fn enabled(machine: &Value, name: &str) -> bool {
    tool_entry(machine, name).is_some_and(|tool| tool["availability"]["enabled"] == true)
}

/// The one spelling of the per-tool query-schema command, in every catalog view.
const QUERY_COMMAND: &str =
    "octocode-mcp schema <tool> --view query [--select operation=VALUE[,FIELD=VALUE]]";

/// The CLI's own notes, after the shared instructions in the full catalog:
/// core's text (`agentText.cliNotes` in the embedded presentation).
fn cli_notes(presentation: &Value) -> &str {
    presentation["agentText"]["cliNotes"]
        .as_str()
        .unwrap_or_default()
}

/// Core's instructions (embedded through config) composed for the tools
/// `available` says exist: the routes whose tools are all there, then each such
/// tool's block. Served by MCP `initialize` and, with the CLI's own notes, by
/// the full catalog.
pub(super) fn instructions(
    presentation: &Value,
    machine: &Value,
    available: impl Fn(&str) -> bool,
) -> String {
    octocode_runtime_base::contracts::compose_for_storage(
        presentation,
        available,
        storage_is_persistent(machine),
    )
}

/// What prints the tool-flow guide: the CLI's reader of the MCP resource.
const TOOL_FLOW_COMMAND: &str = "octocode-mcp schema --view flow";

/// Enabled tools and discovery commands; the full view adds instructions,
/// the grammar inventory, setup routes and field summaries.
pub(super) fn catalog(machine: &Value, view: Option<&str>) -> Result<Value, SchemaError> {
    if view.is_some_and(|view| view != "full") {
        return Err(usage(
            "Without a tool, only --view full, flow or routing is supported.",
        ));
    }
    let presentation = presentation()?;
    let listed: Vec<Value> = tools(presentation)
        .filter_map(|tool| {
            let name = tool["name"].as_str()?;
            tool_entry(machine, name).filter(|_| enabled(machine, name))?;
            let mut row = json!({
                "name": name,
                "title": tool["title"],
                "when": octocode_runtime_base::contracts::cli_tool_trigger(name),
            });
            if let Some(id) = octocode_runtime_base::id::ToolId::from_name(name) {
                row["section"] = json!(id.section().as_str());
            }
            if view.is_some()
                && let Some(limit) = octocode_runtime_base::id::ToolId::from_name(name)
                    .and_then(octocode_runtime_base::contracts::batch_limit)
            {
                row["maxQueries"] = json!(limit);
                row["inputSchema"] = cli_input(machine, tool);
            }
            row["when"] = without_unlisted_clauses(
                &row["when"],
                &tool["mcp"]["gatedClauses"],
                materialize_enabled(machine),
                |needs| enabled(machine, needs),
            );
            Some(row)
        })
        .collect();
    let mut value = json!({
        "kind": "octocode.toolCatalog",
        "version": 1,
        "toolCount": listed.len(),
        "commands": {
            "run": "octocode-mcp <tool> '<json>' (or --input FILE|-)",
            "query": QUERY_COMMAND,
            "variants": "octocode-mcp schema <tool> --view variants",
            // First-run setup an agent cannot discover from the tool list.
            "setup": {
                "auth": format!(
                    "octocode-mcp auth status (login: {})",
                    octocode_providers::github::GITHUB_LOGIN_COMMAND
                ),
                "mcp": "octocode-mcp install --ide <id> (ids: octocode-mcp install --list)",
                "skills": "octocode-mcp skill install --all --platform <claude|codex|cursor|...> --global",
            },
        },
        "instructions": format!(
            "{}\n{}",
            instructions(presentation, machine, |name| enabled(machine, name)),
            cli_notes(presentation)
        ),
    });
    if let Some(grammars) = grammar_instruction(&machine["grammarCapabilities"]) {
        value["grammars"] = Value::String(grammars);
    }
    if view.is_some() {
        if let Ok(executable) = std::env::current_exe() {
            value["executable"] = json!(executable);
        }
        value["grammarCapabilities"] = machine["grammarCapabilities"].clone();
        value["sourceDecoding"] = machine["sourceDecoding"].clone();
    }
    value["tools"] = Value::Array(listed);
    if view.is_none() {
        if let Some(catalog) = value.as_object_mut() {
            catalog.remove("grammars");
            catalog.remove("instructions");
        }
        value["commands"] = json!({
            "run": "octocode-mcp <tool> '<json>' (or --input FILE|-)",
            "query": QUERY_COMMAND,
            "full": "octocode-mcp schema --view full",
            "flow": TOOL_FLOW_COMMAND
        });
    }
    Ok(value)
}

/// Private bootstrap for the graph launcher. Reuse the exact five schema
/// views it requests separately on older engines, including each package's
/// own availability filter and each operation's target constraint.
pub(super) fn graph_run(machine: Value) -> Result<Value, SchemaError> {
    let graph = ToolPackage::Graph.select(machine.clone());
    let research = ToolPackage::Research.select(machine);
    let mut views = vec![
        package_catalog(&research, Some("full"), ToolPackage::Research)?,
        package_catalog(&graph, Some("full"), ToolPackage::Graph)?,
    ];
    for operation in ["unresolved", "witnesses", "symbols"] {
        views.push(tool_view(
            &graph,
            "graphQuery",
            None,
            Some(&format!("operation={operation}")),
        )?);
    }
    Ok(Value::Array(views))
}

pub(super) fn package_catalog(
    machine: &Value,
    view: Option<&str>,
    package: ToolPackage,
) -> Result<Value, SchemaError> {
    let mut result = catalog(machine, view)?;
    if package == ToolPackage::Graph {
        result["commands"] = json!({
            "run": "octocode-graph <tool> '<json>' (or --input FILE|-)",
            "query": "octocode-graph schema <tool> --view query [--select operation=VALUE]",
            "full": "octocode-graph schema --view full",
        });
    }
    Ok(result)
}

/// What every form of tool `name` requires, for the root help's entry per
/// tool, as `;`-separated parts: the fields every form shares, then
/// `operation a|b: f` for the operations that also need `f`
/// (`owner, repo; operation pullRequest|issue: number; commit: ref`); `none`
/// when every field is optional. A form that only adds fields to another
/// form of the same operations (a `view`, `ranges`) is that form narrowed,
/// so the wider form stands for it. Read from the variants view
/// `schema <tool> --view variants` serves, so the entry and that view never
/// disagree.
pub(super) fn required_by_operation(name: &str) -> Option<Vec<String>> {
    let tool = tool_entry(presentation().ok()?, name)?;
    let strings = |value: &Value| -> Vec<String> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    let forms: Vec<(Vec<String>, Vec<String>)> = tool["views"]["variants"]["variants"]
        .as_array()?
        .iter()
        .map(|form| (strings(&form["operations"]), strings(&form["requires"])))
        .collect();
    let narrows = |(operations, requires): &(Vec<String>, Vec<String>)| {
        forms.iter().any(|(wider_operations, wider_requires)| {
            operations.iter().all(|op| wider_operations.contains(op))
                && wider_requires.len() < requires.len()
                && wider_requires.iter().all(|field| requires.contains(field))
        })
    };
    // One group per required field set: the operations that need exactly it.
    let mut groups: Vec<(Vec<String>, Vec<String>)> = Vec::new();
    for (operations, requires) in forms.iter().filter(|form| !narrows(form)) {
        let fields: Vec<String> = requires
            .iter()
            .filter(|field| *field != "operation")
            .cloned()
            .collect();
        let same = |group: &&mut (Vec<String>, Vec<String>)| {
            group.1.len() == fields.len() && fields.iter().all(|field| group.1.contains(field))
        };
        match groups.iter_mut().find(same) {
            Some(group) => {
                for op in operations {
                    if !group.0.contains(op) {
                        group.0.push(op.clone());
                    }
                }
            }
            None => groups.push((operations.clone(), fields)),
        }
    }
    let shared: Vec<String> = groups.first().map_or_else(Vec::new, |(_, fields)| {
        fields
            .iter()
            .filter(|field| groups.iter().all(|group| group.1.contains(field)))
            .cloned()
            .collect()
    });
    let mut parts = Vec::new();
    if !shared.is_empty() {
        parts.push(shared.join(", "));
    }
    let mut lead = "operation ";
    for (operations, fields) in &groups {
        let rest = fields
            .iter()
            .filter(|field| !shared.contains(field))
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        // A form selected by no operation: its own fields, as an alternative.
        if operations.is_empty() {
            if !rest.is_empty() {
                parts.push(rest);
            }
            continue;
        }
        let ops = operations.join("|");
        parts.push(if rest.is_empty() {
            format!("{lead}{ops}")
        } else {
            format!("{lead}{ops}: {rest}")
        });
        lead = "";
    }
    if parts.is_empty() {
        parts.push("none".to_owned());
    }
    Some(parts)
}

/// The command that prints what `name`'s output fields mean.
pub(super) fn output_command(name: &str) -> String {
    format!(
        "{} schema {name} --view output",
        ToolPackage::for_name(name).cli()
    )
}

/// A name no tool of `package` carries: the tools it does serve, and where
/// a tool of the other package runs.
pub(super) fn unknown_tool(machine: &Value, package: ToolPackage, name: &str) -> SchemaError {
    let known = tools(machine)
        .filter_map(|tool| tool["name"].as_str())
        .filter(|tool| enabled(machine, tool))
        .collect::<Vec<_>>()
        .join(", ");
    let elsewhere = package
        .elsewhere_note(name)
        .map(|note| format!(". {note}"))
        .unwrap_or_default();
    usage(format!(
        "Unknown tool: {name}. Known tools: {known}{elsewhere}"
    ))
}

/// `octocode-mcp schema <tool> [--view] [--select]`.
pub(super) fn tool_view(
    machine: &Value,
    name: &str,
    view: Option<&str>,
    select: Option<&str>,
) -> Result<Value, SchemaError> {
    let presentation = presentation()?;
    let Some(tool) = tool_entry(presentation, name) else {
        return Err(unknown_tool(machine, ToolPackage::default(), name));
    };
    match view {
        // The tool-flow guide and the host routing hint describe the whole
        // surface: there is no per-tool form of them.
        Some(catalog @ ("flow" | "routing")) => {
            return Err(usage(format!(
                "--view {catalog} describes the whole surface: run `{} schema --view {catalog}` without a tool name.",
                ToolPackage::for_name(name).cli()
            )));
        }
        Some("full") => {
            if select.is_some() {
                return Err(usage("--select requires the query view and a tool name"));
            }
            return full_view(machine, name, tool);
        }
        _ => {}
    }
    if view == Some("output") {
        if select.is_some() {
            return Err(usage("--select requires the query view and a tool name"));
        }
        return output_view(tool);
    }
    let view = view.unwrap_or("query");
    if tool["views"].get(view).is_none() {
        return Err(usage(
            "A tool's views: query (default), variants, output or full (all three); flow and routing are catalog views: `octocode-mcp schema --view flow|routing` without a tool.",
        ));
    }
    let mut value = match select {
        // The query view states the input contract once: its query fields.
        // The call envelope around them (`{"queries":[…]}` or
        // `{"cursor":"…"}`) is the same for every tool and `--help` states
        // it, so the envelope's copy of the fields is not repeated.
        // A selected row is one operation's own view: it prints the
        // description that operation's MCP resource prints, which never
        // sends the reader back to the view it is reading.
        _ if view == "query" => {
            let description = match select {
                Some(selection) => {
                    &tool["selections"][selected(tool, machine, selection)?]["description"]
                }
                None => &tool["views"]["query"]["description"],
            };
            json!({
                "name": name,
                "description": description,
                "querySchema": query_row(tool, machine, select)?.schema,
            })
        }
        None => {
            let mut variants = tool["views"][view].clone();
            let hidden = hidden_operations(tool, |name| enabled(machine, name));
            if !hidden.is_empty()
                && let Some(forms) = variants.get_mut("variants").and_then(Value::as_array_mut)
            {
                forms.retain_mut(|form| {
                    let Some(ops) = form["operations"].as_array_mut() else {
                        return true;
                    };
                    if ops.is_empty() {
                        return true;
                    }
                    ops.retain(|op| op.as_str().is_none_or(|name| !hidden.contains(&name)));
                    !ops.is_empty()
                });
            }
            variants
        }
        Some(_) => {
            return Err(usage("--select requires the query view and a tool name"));
        }
    };
    // The same description an MCP host is listed: no clause that sends the
    // agent to a tool this runtime does not offer.
    if value.get("description").is_some() {
        value["description"] = without_unlisted_clauses(
            &value["description"],
            &tool["mcp"]["gatedClauses"],
            materialize_enabled(machine),
            |needs| enabled(machine, needs),
        );
    }
    if octocode_runtime_base::id::ToolId::from_name(name)
        .is_some_and(octocode_runtime_base::id::ToolId::lists_lsp_servers)
        && let (Some(description), Some(servers)) = (
            value["description"].as_str(),
            machine["lspServers"].as_array(),
        )
    {
        let servers: Vec<&str> = servers.iter().filter_map(Value::as_str).collect();
        value["description"] = Value::String(with_lsp_servers(description, &servers));
    }
    if name == "ghStructure" && !materialize_enabled(machine) {
        strip_materialize_mode(&mut value);
    }
    value["availability"] = tool_entry(machine, name)
        .map(|entry| entry["availability"].clone())
        .unwrap_or_else(|| json!({ "enabled": false }));
    value["run"] = Value::String(format!(
        "{} {name} '<json>'",
        ToolPackage::for_name(name).cli()
    ));
    Ok(value)
}

/// The full request envelope retains every public field, including those
/// omitted from the compact listing. Select the same operation gates as the row.
pub(super) fn full_input(tool: &Value, enabled: impl Fn(&str) -> bool) -> Value {
    let view = &tool["views"]["query"];
    match unlisted_gate(&tool["mcp"], enabled) {
        Some(key) => view["gatedViews"][key]["inputSchema"].clone(),
        None => view["inputSchema"].clone(),
    }
}

fn cli_input(machine: &Value, tool: &Value) -> Value {
    let mut input = full_input(tool, |name| enabled(machine, name));
    if tool["name"] == "ghStructure" && !materialize_enabled(machine) {
        strip_materialize_mode(&mut input);
    }
    input
}

/// `--view full` of one tool: its query, variants and output views together.
fn full_view(machine: &Value, name: &str, tool: &Value) -> Result<Value, SchemaError> {
    let views = ["query", "variants", "output"]
        .into_iter()
        .map(|view| Ok((view.to_owned(), tool_view(machine, name, Some(view), None)?)))
        .collect::<Result<serde_json::Map<String, Value>, SchemaError>>()?;
    // Graph answers can hand verification to the research launcher. Its
    // tools are absent from the graph catalog even when a lead is valid.
    let graph = ToolPackage::for_name(name) == ToolPackage::Graph;
    let output = result_schema(
        name,
        |peer| {
            enabled(machine, peer)
                || (graph && ToolPackage::for_name(peer) == ToolPackage::Research)
        },
        materialize_enabled(machine),
    )
    .ok_or_else(|| SchemaError {
        message: format!("Missing embedded output schema for {name}"),
        exit: 5,
    })?;
    Ok(json!({
        "inputSchema": cli_input(machine, tool),
        "outputSchema": output,
        "tool": name,
        "title": tool["title"],
        "summary": tool["summary"],
        "availability": tool_entry(machine, name)
            .map(|entry| entry["availability"].clone())
            .unwrap_or_else(|| json!({ "enabled": false })),
        "views": views,
    }))
}

/// Whether the catalog's runtime keeps files on disk (`persistentStorage`);
/// a catalog that states nothing is taken as persistent.
pub(super) fn storage_is_persistent(catalog: &Value) -> bool {
    catalog["persistentStorage"].as_bool() != Some(false)
}

/// CLI catalogs keep availability under each tool's availability object.
fn materialize_enabled(machine: &Value) -> bool {
    storage_is_persistent(machine)
        && enabled(
            machine,
            octocode_runtime_base::execution::availability::MATERIALIZE_READER.as_str(),
        )
}

/// `description` without the gated clauses (presentation `gatedClauses`:
/// `needs`, `text`, `otherwise`) whose tool `listed` says is missing: a
/// session is never sent to a tool it does not list. A clause is in the
/// description word for word (core holds that), so dropping it leaves the
/// sentences around it whole. `otherwise` takes its place when stated.
pub(super) fn without_unlisted_clauses(
    description: &Value,
    clauses: &Value,
    materialize: bool,
    listed: impl Fn(&str) -> bool,
) -> Value {
    let Some(text) = description.as_str() else {
        return description.clone();
    };
    let kept = clauses
        .as_array()
        .into_iter()
        .flatten()
        .filter(|clause| {
            (!materialize && clause["materialize"] == true)
                || clause["needs"].as_str().is_none_or(|needs| !listed(needs))
        })
        .filter_map(|clause| {
            let otherwise = clause["otherwise"].as_str().unwrap_or_default();
            Some((clause["text"].as_str()?, otherwise))
        })
        .fold(text.to_owned(), |text, (clause, otherwise)| {
            text.replacen(clause, otherwise, 1)
        });
    Value::String(kept)
}

fn hidden_operations(tool: &Value, enabled: impl Fn(&str) -> bool) -> Vec<&str> {
    tool["mcp"]["gatedOperations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|gate| gate["needs"].as_str().is_some_and(|peer| !enabled(peer)))
        .filter_map(|gate| gate["operation"].as_str())
        .collect()
}

/// The key of the gated view a runtime serves (presentation
/// `gatedOperations`: `needs`, `operation`; `gatedViews` keyed by the unlisted
/// tools, sorted and joined with ","): `None` while every tool a gated
/// operation runs on is `listed`, so the full schema stands.
pub(super) fn unlisted_gate(mcp: &Value, listed: impl Fn(&str) -> bool) -> Option<String> {
    let mut unlisted = mcp["gatedOperations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|gate| gate["needs"].as_str())
        .filter(|needs| !listed(needs))
        .collect::<Vec<_>>();
    unlisted.sort_unstable();
    unlisted.dedup();
    (!unlisted.is_empty()).then(|| unlisted.join(","))
}

/// Removes `ghStructure`'s `materialize` mode from an advertised description,
/// schema, signature or view: the property (a signature's field line), its
/// name in field lists, and its mentions in text. Hosts and agents then never
/// see a mode this runtime refuses.
pub(super) fn strip_materialize_mode(value: &mut Value) {
    match value {
        Value::String(text) => {
            let declared = |line: &str| {
                let line = line.trim_start();
                line.starts_with("materialize: ") || line.starts_with("materialize?: ")
            };
            if text.lines().any(declared) {
                *text = text
                    .lines()
                    .filter(|line| !declared(line))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            *text = text
                .replace(", materialize", "")
                .replace("materialize, ", "")
                .replace("/materialize", "")
                .replace("materialize/", "");
        }
        Value::Array(items) => {
            items.retain(|item| item.as_str() != Some("materialize"));
            items.iter_mut().for_each(strip_materialize_mode);
        }
        Value::Object(map) => {
            if let Some(Value::Object(properties)) = map.get_mut("properties") {
                properties.remove("materialize");
            }
            map.values_mut().for_each(strip_materialize_mode);
        }
        _ => {}
    }
}

/// The lspSearch description with the language servers this runtime
/// resolves, as the last sentence of its `<when>` text:
/// `Servers found here: rust, ts/js.` (what this host has, not what Octocode supports).
pub(super) fn with_lsp_servers(description: &str, servers: &[&str]) -> String {
    let note = if servers.is_empty() {
        "No language server found.".to_owned()
    } else {
        format!("Servers found here: {}.", servers.join(", "))
    };
    description.replacen("</when>", &format!(" {note}</when>"), 1)
}

/// One `FIELD=VALUE` pair of a selection; a JSON-quoted value reads as the
/// bare one.
fn pair(text: &str) -> Option<(&str, String)> {
    let (field, raw) = text.split_once('=')?;
    let (field, raw) = (field.trim(), raw.trim());
    if field.is_empty() || raw.is_empty() {
        return None;
    }
    let value = serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw.to_owned());
    Some((field, value))
}

/// The schema a `#/$defs/<name>` reference of `schema` names, through
/// chained references; `at` itself when it is none.
fn resolved<'a>(schema: &'a Value, mut at: &'a Value) -> &'a Value {
    while let Some(target) = at["$ref"]
        .as_str()
        .and_then(|reference| reference.strip_prefix("#/$defs/"))
        .and_then(|name| schema["$defs"].get(name))
    {
        at = target;
    }
    at
}

/// The values the forms of a selected row (`row["querySchema"]`: one object,
/// or alternatives of them) let `field` take: `None` when no form has the
/// field, an empty list when one takes any value.
fn admitted(row: &Value, field: &str) -> Option<Vec<String>> {
    let schema = &row["querySchema"];
    let resolve = |at| resolved(schema, at);
    let forms = ["anyOf", "oneOf"]
        .iter()
        .flat_map(|key| schema[*key].as_array().into_iter().flatten())
        .chain([schema]);
    let mut values = Vec::new();
    let mut open = false;
    let mut found = false;
    for property in forms.filter_map(|form| resolve(form)["properties"].get(field)) {
        found = true;
        let property = resolve(property);
        let closed: Vec<&Value> = property
            .get("const")
            .into_iter()
            .chain(property["enum"].as_array().into_iter().flatten())
            .collect();
        open |= closed.is_empty();
        for value in closed {
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            if !values.contains(&text) {
                values.push(text);
            }
        }
    }
    found.then(|| if open { Vec::new() } else { values })
}

/// The row a query view serves, as JSON for programs and as the
/// compact form an agent reads (`signature`, `legend`).
pub(super) struct QueryRow<'a> {
    pub schema: &'a Value,
    pub lean: &'a Value,
}

/// The row `schema <tool>` serves: with `select`, the selection it names;
/// else the row this runtime admits, without an operation whose tool it does
/// not enable (as its MCP listing serves it); else the tool's query row.
pub(super) fn query_row<'a>(
    tool: &'a Value,
    machine: &Value,
    select: Option<&str>,
) -> Result<QueryRow<'a>, SchemaError> {
    let lean = &tool["lean"];
    if let Some(selection) = select {
        let key = selected(tool, machine, selection)?;
        return Ok(QueryRow {
            schema: &tool["selections"][&key]["querySchema"],
            lean: &lean["selections"][&key],
        });
    }
    let gated = unlisted_gate(&tool["mcp"], |needs| enabled(machine, needs)).and_then(|key| {
        let schema = tool["views"]["query"]["gatedViews"]
            .get(&key)?
            .get("querySchema")?;
        Some(QueryRow {
            schema,
            lean: &lean["gated"][&key],
        })
    });
    Ok(gated.unwrap_or(QueryRow {
        schema: &tool["views"]["query"]["querySchema"],
        lean: &lean["query"],
    }))
}

/// The key of the `--select operation=X[,FIELD=VALUE]` row: that
/// operation's row, and with a second pair the row the presentation narrows
/// to it (`operation=match,view=content`). Where the presentation tells the
/// operation's forms apart by no such pair, a pair one of the forms admits
/// selects the operation's row: nothing narrower exists.
fn selected(tool: &Value, machine: &Value, selection: &str) -> Result<String, SchemaError> {
    let expects = || {
        usage("--select expects operation=VALUE[,FIELD=VALUE], e.g. operation=match,view=content")
    };
    let mut pairs = selection.split(',').map(pair);
    let (Some(Some((field, operation))), second, None) = (pairs.next(), pairs.next(), pairs.next())
    else {
        return Err(expects());
    };
    if field != "operation" {
        return Err(expects());
    }
    let key = format!("operation={operation}");
    let hidden = hidden_operations(tool, |name| enabled(machine, name));
    let row = tool["selections"]
        .get(&key)
        .filter(|_| !hidden.contains(&operation.as_str()))
        .ok_or_else(|| {
            let known = tool["variantNames"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|name| !hidden.contains(name))
                .collect::<Vec<_>>()
                .join(", ");
            usage(if known.is_empty() {
                "This tool has no operations to select.".to_owned()
            } else {
                format!("Unknown operation: {operation}. Operations: {known}")
            })
        })?;
    let Some(second) = second else {
        return Ok(key);
    };
    let (field, value) = second.ok_or_else(expects)?;
    let narrowed = format!("{key},{field}={value}");
    if tool["selections"].get(&narrowed).is_some() {
        return Ok(narrowed);
    }
    match admitted(row, field) {
        None => Err(usage(format!(
            "operation={operation} has no field {field}."
        ))),
        Some(values) if !values.is_empty() && !values.contains(&value) => Err(usage(format!(
            "operation={operation} takes {field}: {}",
            values.join(", ")
        ))),
        Some(_) => Ok(key),
    }
}

#[cfg(test)]
mod tests;
