//! The research references an MCP agent can read on demand. Each is
//! static reference is embedded from its skill source: one file, or for the tool-flow guide its
//! parts joined in order. The guide links the others by relative path, so
//! every file it reaches is served under a URI that resolves the same
//! relative link (`octocode://research/<file>`).
//! The instructions name none of them: a client finds them through
//! `resources/list`, so a session that never reads these pays nothing for them.
use super::protocol::{Resource, ResourceContents, ResourceTemplate, Tool};
use crate::cli::schema;
use octocode_runtime_base::id::ToolId;
use serde_json::Value;
use std::sync::LazyLock;

const INSTRUCTIONS: &str = "octocode://research/instructions";
const MARKDOWN: &str = "text/markdown";
const TOOL_INDEX: &str = "octocode://contract/tools";
const JSON: &str = "application/json";
/// A contract view: compact signatures and field meanings, as text.
const TEXT: &str = "text/plain";

struct Reference {
    uri: &'static str,
    name: &'static str,
    title: &'static str,
    text: fn() -> &'static str,
}

/// A reference's description: core's text, by the reference's name
/// (`agentText.resources` in the embedded presentation).
fn description(name: &str) -> &'static str {
    octocode_runtime_base::contracts::resource_description(name).unwrap_or_default()
}

macro_rules! reference_file {
    ($file:literal) => {
        include_str!(concat!(
            "../../../../../../../skills/octocode-research/references/",
            $file
        ))
    };
}

/// The tool-flow resource; the CLI serves [`tool_flow`] as `schema --view flow`.
pub(in crate::cli) const TOOL_FLOW_URI: &str = "octocode://research/tool-flow";

/// The tool-flow guide's skill source files, in served order: the order the
/// first part's opening line links the others.
const TOOL_FLOW_PARTS: [&str; 4] = [
    reference_file!("tool-flow.md"),
    reference_file!("tool-flow-shape.md"),
    reference_file!("tool-flow-carry.md"),
    reference_file!("tool-flow-recover.md"),
];

/// One guide from its parts. A part opens with one line for a skill reader
/// (when to load the file, links to the sibling files); the guide serves the
/// parts as one text, so it leaves that line out and keeps each part's
/// sections, a blank line between parts.
fn joined(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|part| part.split_once("\n\n").map_or("", |(_, sections)| sections))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The tool-flow guide: one served text from its part files.
pub(in crate::cli) fn tool_flow() -> &'static str {
    static GUIDE: LazyLock<String> = LazyLock::new(|| joined(&TOOL_FLOW_PARTS));
    &GUIDE
}

/// Project only guidance for this connection. The standalone CLI keeps
/// the original guide, including routes served by the graph package.
fn restricted_reference(body: &str, tools: &[Tool]) -> String {
    let enabled = |name: &str| tools.iter().any(|tool| tool.name == name);
    let hidden: Vec<_> = ToolId::ALL
        .into_iter()
        .filter(|id| !enabled(id.as_str()))
        .collect();
    let has_field = |tool: &str, field: &str| {
        tools.iter().find(|t| t.name == tool).is_some_and(|t| {
            t.input_schema
                .get("properties")
                .and_then(|properties| properties.pointer("/queries/items/properties"))
                .and_then(|fields| fields.get(field))
                .is_some()
        })
    };
    let materialize = has_field("ghStructure", "materialize");
    let files = has_field("clasify", "resources");
    let source = has_field("clasify", "source");
    let supported = |line: &str| {
        !hidden.iter().any(|id| line.contains(id.as_str()))
            && (materialize
                || !line.contains("materialize:true") && !line.contains("next.continueMaterialize"))
    };
    if body.lines().all(supported) {
        return body.to_owned();
    }
    let mut sections = body.split("\n## ");
    let mut result = sections
        .next()
        .unwrap_or_default()
        .trim_end()
        .split("\n\n")
        .filter_map(|block| scoped_block(block, supported))
        .collect::<Vec<_>>()
        .join("\n\n");
    for section in sections {
        let Some((heading, contents)) = section.split_once('\n') else {
            continue;
        };
        let scout = heading.starts_with("Scout:");
        if !supported(heading)
            || (scout && !enabled("clasify"))
            || (heading == "Graph" && !enabled("graphQuery"))
            || (heading == "Batch pinned reads" && !enabled("ghGetFileContent"))
            || (heading == "History" && !enabled("ghGetHistoryItem") && !enabled("ghSearchHistory"))
        {
            continue;
        }
        let allow = |line: &str| {
            if !supported(line) {
                return false;
            }
            if !scout {
                return true;
            }
            if !source && (line.contains("`source.tool`") || line.contains("`source`")) {
                return false;
            }
            if !files && (line.contains("`resources`") || line.contains("`assets`")) {
                return false;
            }
            true
        };
        let blocks: Vec<_> = contents
            .trim()
            .split("\n\n")
            .filter_map(|block| scoped_block(block, allow))
            .collect();
        if blocks.is_empty()
            || (heading.starts_with("Route:") && !blocks.iter().any(|block| block.starts_with('|')))
        {
            continue;
        }
        if !result.is_empty() {
            result.push_str("\n\n");
        }
        result.push_str("## ");
        result.push_str(heading);
        result.push_str("\n\n");
        result.push_str(&blocks.join("\n\n"));
    }
    result
}

/// Keep a code example intact. Keep a table only if at least one data
/// row survives after its header and alignment rule.
fn scoped_block(block: &str, allow: impl Fn(&str) -> bool) -> Option<String> {
    if block.starts_with("```") {
        return block.lines().all(allow).then(|| block.to_owned());
    }
    let lines: Vec<_> = block.lines().filter(|line| allow(line)).collect();
    if lines.is_empty() || (block.starts_with('|') && lines.len() <= 2) {
        return None;
    }
    Some(lines.join("\n"))
}

/// Keep every output field explanation. Where one names an unavailable
/// reader, use its public title to explain the reference without advertising
/// an executable tool name.
fn scoped_output(mut text: String, tools: &[Tool]) -> Option<String> {
    let presentation = octocode_runtime_base::contracts::cli_presentation().ok()?;
    for id in ToolId::ALL {
        let name = id.as_str();
        if text.contains(name) && !tools.iter().any(|tool| tool.name == name) {
            let title = schema::tool_entry(presentation, name)?["title"].as_str()?;
            text = text.replace(name, &format!("{title} (unavailable)"));
        }
    }
    Some(text)
}

const REFERENCES: [Reference; 4] = [
    Reference {
        uri: TOOL_FLOW_URI,
        name: "tool-flow",
        title: "Octocode research tool flow",
        text: tool_flow,
    },
    Reference {
        uri: "octocode://research/evidence.md",
        name: "evidence",
        title: "Octocode evidence rules",
        text: || reference_file!("evidence.md"),
    },
    Reference {
        uri: "octocode://research/protocol-catalog.md",
        name: "protocol-catalog",
        title: "Octocode protocol catalog",
        text: || reference_file!("protocol-catalog.md"),
    },
    Reference {
        uri: "octocode://research/configuration.md",
        name: "configuration",
        title: "Octocode configuration",
        text: || reference_file!("configuration.md"),
    },
];

#[cfg(test)]
mod tests;

/// One tool's output view (`schema <tool> --view output`) as a resource.
const OUTPUT_VIEW: &str = "octocode://contract/output/";
/// One operation's input row (`schema <tool> --select operation=X`): its signature.
const INPUT_VIEW: &str = "octocode://contract/input/";

/// Tools with shorter discovery notes serve their full operation views on demand.
fn has_operation_view(tool: &str) -> bool {
    tool == "structureSearch"
}

pub(super) fn templates<'a>(tools: impl Iterator<Item = &'a str>) -> Vec<ResourceTemplate> {
    let schemas = ResourceTemplate::new(
        format!("{TOOL_INDEX}/{{names}}"),
        "Enabled tool definitions by comma-separated name",
    )
    .with_mime_type(JSON);
    tools
        .filter(|tool| has_operation_view(tool))
        .map(|tool| {
            ResourceTemplate::new(
                format!("{INPUT_VIEW}{tool}/{{operation}}"),
                format!("{tool} operation schema"),
            )
            .with_mime_type(TEXT)
        })
        .chain([schemas])
        .collect()
}

/// Every served reference and the output view of each listed tool, for
/// `resources/list`.
pub(super) fn list<'a>(tools: impl Iterator<Item = &'a str>) -> Vec<Resource> {
    let references = REFERENCES.iter().map(|reference| {
        Resource::new(reference.uri, reference.name)
            .with_title(reference.title)
            .with_description(description(reference.name))
            .with_mime_type(MARKDOWN)
    });
    let output_views = tools.map(|tool| {
        Resource::new(format!("{OUTPUT_VIEW}{tool}"), format!("output-{tool}"))
            .with_title(format!("{tool} output fields"))
            .with_description(format!(
                "What {tool}'s output fields and coverage reasons mean."
            ))
            .with_mime_type(TEXT)
    });
    let index = Resource::new(TOOL_INDEX, "tools")
        .with_title("Enabled tools by name")
        .with_description(
            "Read octocode://contract/tools/{names} for full schemas. Separate names with commas.",
        )
        .with_mime_type(JSON);
    let instructions = Resource::new(INSTRUCTIONS, "instructions")
        .with_title("Research guidance for enabled tools")
        .with_mime_type(MARKDOWN);
    references
        .chain([index, instructions])
        .chain(output_views)
        .collect()
}

/// Start with the session listing so names, descriptions and annotations
/// stay identical even in a signatures-only session. Expand only on demand.
fn definition(tool: &Tool, listed: &[&str], materialize: bool) -> Option<Value> {
    let presentation = octocode_runtime_base::contracts::cli_presentation().ok()?;
    let entry = schema::tool_entry(presentation, &tool.name)?;
    let enabled = |name: &str| listed.contains(&name);
    let mut input = schema::full_input(entry, enabled);
    super::listing::restrict_input(&mut input, &tool.name, listed, materialize);
    let mut definition = serde_json::to_value(tool).ok()?;
    definition["inputSchema"] = input;
    definition["outputSchema"] = schema::result_schema(&tool.name, enabled, materialize)?;
    Some(definition)
}

/// Resolve the whole request before expanding any tool.
fn discovery(uri: &str, suffix: &str, tools: &[Tool]) -> Option<ResourceContents> {
    let text = if suffix.is_empty() {
        let mut names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
        names.sort_unstable();
        serde_json::to_string(&names).ok()?
    } else {
        // URI template expansion can percent-encode the delimiter. Tool
        // names are literal and a request can never exceed the catalog.
        let names = suffix.strip_prefix('/')?;
        if names.len() > tools.iter().map(|t| t.name.len() + 3).sum::<usize>() {
            return None;
        }
        let decoded = names.replace("%2C", ",").replace("%2c", ",");
        let mut selected = Vec::new();
        for name in decoded.split(',') {
            let tool = tools.iter().find(|t| t.name == name)?;
            if selected.iter().any(|prior: &&Tool| prior.name == name) {
                return None;
            }
            selected.push(tool);
        }
        let listed = tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>();
        let materialize = tools.iter().any(|tool| {
            tool.name == "ghStructure"
                && tool
                    .input_schema
                    .get("properties")
                    .and_then(|p| p.pointer("/queries/items/properties/materialize"))
                    .is_some()
        });
        let definitions = selected
            .into_iter()
            .map(|tool| definition(tool, &listed, materialize))
            .collect::<Option<Vec<_>>>()?;
        serde_json::to_string(&definitions).ok()?
    };
    Some(ResourceContents::text(text, uri).with_mime_type(JSON))
}

/// The contents of one served reference, or `None` for an unknown URI.
pub(super) fn read(uri: &str, tools: &[Tool], instructions: &str) -> Option<ResourceContents> {
    if uri == INSTRUCTIONS {
        return Some(ResourceContents::text(instructions.to_owned(), uri).with_mime_type(MARKDOWN));
    }
    if let Some(suffix) = uri.strip_prefix(TOOL_INDEX) {
        return discovery(uri, suffix, tools);
    }
    let enabled = |name: &str| tools.iter().any(|tool| tool.name == name);
    if let Some(rest) = uri.strip_prefix(INPUT_VIEW) {
        let (tool, operation) = rest.split_once('/')?;
        if !has_operation_view(tool) || !enabled(tool) || operation.contains(',') {
            return None;
        }
        let view = schema::text::operation(tool, operation)?;
        let entry = schema::tool_entry(
            octocode_runtime_base::contracts::cli_presentation().ok()?,
            tool,
        )?;
        let Value::String(text) = schema::without_unlisted_clauses(
            &Value::String(view),
            &entry["mcp"]["gatedClauses"],
            true,
            enabled,
        ) else {
            return None;
        };
        return Some(ResourceContents::text(text, uri).with_mime_type(TEXT));
    }
    if let Some(tool) = uri.strip_prefix(OUTPUT_VIEW) {
        if !enabled(tool) {
            return None;
        }
        let view = schema::output_of(tool)?;
        let text = scoped_output(schema::text::output(&view), tools)?;
        return Some(ResourceContents::text(text, uri).with_mime_type(TEXT));
    }
    let reference = REFERENCES.iter().find(|reference| reference.uri == uri)?;
    let body = restricted_reference((reference.text)(), tools);
    Some(ResourceContents::text(body, reference.uri).with_mime_type(MARKDOWN))
}
