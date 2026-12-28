//! What an agent reads from `schema` and the MCP contract resources: every
//! view as text, each schema in it as the compact signature that
//! `octocode-config` stores beside the JSON row (`lean`), with the legend of
//! just the notations it uses, once per output. Nothing here renders a
//! schema: it prints what the presentation stores, after the same runtime
//! choices the JSON views make (the gated row, materialize, enabled tools).
use super::{
    QueryRow, SchemaError, ToolPackage, materialize_enabled, package_catalog, presentation,
    query_row, strip_materialize_mode, tool_entry, tool_view, tools,
};
use serde_json::Value;

/// The `lean` form of `row`, as this runtime serves it: a runtime that
/// refuses materialize names it nowhere.
fn signature(tool: &Value, row: &QueryRow<'_>, machine: &Value) -> Result<String, SchemaError> {
    let mut signature = row.lean["signature"].clone();
    if !signature.is_string() {
        return Err(SchemaError {
            message: format!(
                "Embedded CLI presentation has no signature for {}",
                tool["name"].as_str().unwrap_or_default()
            ),
            exit: 5,
        });
    }
    if tool["name"] == "ghStructure" && !materialize_enabled(machine) {
        strip_materialize_mode(&mut signature);
    }
    Ok(signature.as_str().unwrap_or_default().to_owned())
}

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// A tool's header: its name and description, what enables it when it is
/// off, and the command that runs it.
fn header(view: &Value, lines: &mut Vec<String>) {
    // Keep the routing markup for JSON and MCP. On a terminal the lead
    // reads as prose, including any language servers resolved at runtime.
    let description = str_of(&view["description"]);
    let plain = description
        .strip_prefix("<when>")
        .and_then(|text| text.split_once("</when>"))
        .map(|(lead, rest)| format!("{lead}{rest}"));
    lines.push(format!(
        "{}: {}",
        str_of(&view["name"]),
        plain.as_deref().unwrap_or(description)
    ));
    let availability = &view["availability"];
    if availability["enabled"] != true {
        let mut off = "Not enabled here".to_owned();
        if let Some(variable) = availability["envVar"].as_str() {
            off.push_str(&format!(": set {variable}"));
        }
        if let Some(setting) = availability["configuration"].as_str() {
            off.push_str(&format!(": configuration {setting}"));
        }
        if let Some(hint) = availability["hint"].as_str() {
            off.push_str(&format!(". {hint}"));
        }
        lines.push(off);
    }
    if let Some(run) = view["run"].as_str() {
        lines.push(format!("Run: {run}"));
    }
}

/// The legend of the notation the signatures after it use, when they use any.
fn legend(legend: &Value, lines: &mut Vec<String>) {
    let legend = str_of(legend);
    if !legend.is_empty() {
        lines.push(format!("Legend: {legend}"));
    }
}

/// `schema <tool> [--view …] [--select …]` as text.
pub(in crate::cli) fn tool(
    machine: &Value,
    name: &str,
    view: Option<&str>,
    select: Option<&str>,
) -> Result<String, SchemaError> {
    let value = tool_view(machine, name, view, select)?;
    match view.unwrap_or("query") {
        "full" => ["query", "variants", "output"]
            .into_iter()
            .map(|part| tool(machine, name, Some(part), None))
            .collect::<Result<Vec<_>, _>>()
            .map(|parts| parts.join("\n\n")),
        "output" => Ok(output(&value)),
        "variants" => Ok(variants(&value)),
        _ => {
            // tool_view found the tool and its row: the same lookup cannot fail here.
            let entry = tool_entry(presentation()?, name).ok_or_else(|| SchemaError {
                message: format!("Embedded CLI presentation has no tool {name}"),
                exit: 5,
            })?;
            let row = query_row(entry, machine, select)?;
            let signature = signature(entry, &row, machine)?;
            let mut lines = Vec::new();
            header(&value, &mut lines);
            legend(&row.lean["legend"], &mut lines);
            lines.push(signature);
            Ok(lines.join("\n"))
        }
    }
}

/// `--view variants`: each form, the fields it requires and takes, and its
/// example row (sent as `{"queries":[row]}`).
fn variants(value: &Value) -> String {
    let mut lines = Vec::new();
    header(value, &mut lines);
    lines.push("Forms (an example is one row of {\"queries\":[…]}):".to_owned());
    for form in value["variants"].as_array().into_iter().flatten() {
        let name = str_of(&form["name"]);
        let operations = strings(&form["operations"]);
        let requires = strings(&form["requires"]);
        let also: Vec<&str> = strings(&form["fields"])
            .into_iter()
            .filter(|field| !requires.contains(field))
            .collect();
        let mut line = format!("- {name}");
        if !operations.is_empty() && operations != [name] {
            line.push_str(&format!(" (operation {})", operations.join("|")));
        }
        line.push_str(": requires ");
        line.push_str(&if requires.is_empty() {
            "nothing".to_owned()
        } else {
            requires.join(", ")
        });
        if !also.is_empty() {
            line.push_str(&format!("; also {}", also.join(", ")));
        }
        lines.push(line);
        if form
            .get("example")
            .is_some_and(|example| !example.is_null())
        {
            lines.push(format!("  e.g. {}", form["example"]));
        }
    }
    lines.join("\n")
}

/// `--view output` and its MCP resource: what each output field and partial
/// reason means, and the arrays a row split into `rowPart` pieces appends.
pub(in crate::cli) fn output(value: &Value) -> String {
    let mut lines = vec![format!("{} output fields:", str_of(&value["name"]))];
    for (path, meaning) in value["fields"].as_object().into_iter().flatten() {
        lines.push(format!("{path}: {}", str_of(meaning)));
    }
    let reasons = value["partialReasons"]
        .as_object()
        .filter(|map| !map.is_empty());
    if let Some(reasons) = reasons {
        lines.push("partialReasons:".to_owned());
        for (reason, meaning) in reasons {
            lines.push(format!("  {reason}: {}", str_of(meaning)));
        }
    }
    let collections = strings(&value["collectionPaths"]);
    if !collections.is_empty() {
        lines.push(format!(
            "rowPart pieces append these arrays; every other field repeats: {}",
            collections.join(", ")
        ));
    }
    let shaped: Vec<String> = value["collectionRefs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|reference| {
            format!(
                "{} as {}",
                str_of(&reference["path"]),
                str_of(&reference["target"])
            )
        })
        .collect();
    if !shaped.is_empty() {
        lines.push(format!(
            "Arrays appended as another collection is: {}",
            shaped.join(", ")
        ));
    }
    lines.join("\n")
}

/// A JSON object's string members, nested objects by `outer.inner`.
fn members(prefix: &str, value: &Value, lines: &mut Vec<String>) {
    for (key, member) in value.as_object().into_iter().flatten() {
        let key = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match member {
            Value::Object(_) => members(&key, member, lines),
            Value::String(text) => lines.push(format!("{key}: {text}")),
            other => lines.push(format!("{key}: {other}")),
        }
    }
}

/// `schema` and `schema --view full` as text: the enabled tools and the
/// discovery commands; the full view adds the instructions, the grammar
/// inventory, and each tool's signature after one legend for them all.
pub(in crate::cli) fn catalog(
    machine: &Value,
    view: Option<&str>,
    package: ToolPackage,
) -> Result<String, SchemaError> {
    let value = package_catalog(machine, view, package)?;
    let full = view.is_some();
    let mut lines = Vec::new();
    if full {
        lines.push(str_of(&value["instructions"]).to_owned());
        if let Some(grammars) = value["grammars"].as_str() {
            lines.push(grammars.to_owned());
        }
        if !value["sourceDecoding"].is_null() {
            lines.push(format!("Source decoding: {}", value["sourceDecoding"]));
        }
        lines.push(String::new());
    }
    lines.push(format!("{} tools", value["toolCount"]));
    members("", &value["commands"], &mut lines);
    let presentation = presentation()?;
    if full {
        legend(&presentation["signatureLegend"], &mut lines);
    }
    let mut section = "";
    for row in tools(&value) {
        let name = str_of(&row["name"]);
        let in_section = str_of(&row["section"]);
        if in_section != section {
            section = in_section;
            lines.push(String::new());
            lines.push(format!("[{section}]"));
        }
        let limit = row["maxQueries"]
            .as_u64()
            .map(|limit| format!(", up to {limit} queries per call"))
            .unwrap_or_default();
        lines.push(format!(
            "{name} ({}){limit}: {}",
            str_of(&row["title"]),
            str_of(&row["when"])
        ));
        if full {
            let entry = tool_entry(presentation, name).ok_or_else(|| SchemaError {
                message: format!("Embedded CLI presentation has no tool {name}"),
                exit: 5,
            })?;
            let served = query_row(entry, machine, None)?;
            lines.push(signature(entry, &served, machine)?);
        }
    }
    Ok(lines.join("\n"))
}

/// The MCP resource of one operation's row (`octocode://contract/input/<tool>/<operation>`):
/// the row's description, then its signature after its legend.
pub(in crate::cli) fn operation(tool: &str, operation: &str) -> Option<String> {
    let entry = tool_entry(presentation().ok()?, tool)?;
    let key = format!("operation={operation}");
    let lean = entry["lean"]["selections"].get(&key)?;
    let mut lines = vec![format!(
        "{tool} operation {operation}: {}",
        str_of(&entry["selections"][&key]["description"])
    )];
    legend(&lean["legend"], &mut lines);
    lines.push(lean["signature"].as_str()?.to_owned());
    Some(lines.join("\n"))
}
