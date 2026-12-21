//! The research references an MCP agent can read on demand. Each is
//! static reference is embedded from its skill source: one file, or for the tool-flow guide its
//! parts joined in order. The guide links the others by relative path, so
//! every file it reaches is served under a URI that resolves the same
//! relative link (`octocode://research/<file>`).
//! The instructions name none of them: a client finds them through
//! `resources/list`, so a session that never reads these pays nothing for them.
use super::protocol::{Resource, ResourceContents, ResourceTemplate, Tool};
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

/// MCP's optional scout spans a section and table rows. Both the route
/// generator and the carry table mark tool names with backticks. Keep the
/// standalone CLI guide intact and cache the keyless variant independently.
fn without_scout() -> &'static str {
    static GUIDE: LazyLock<String> = LazyLock::new(|| {
        let mut scout = false;
        tool_flow()
            .split_inclusive('\n')
            .filter(|line| {
                if line.starts_with("## ") {
                    scout = line.starts_with("## Scout:");
                }
                !(scout || line.starts_with('|') && line.contains("`clasify`"))
            })
            .collect()
    });
    &GUIDE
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

/// Borrow the exact gated definitions used by tools/list. Resolve the whole
/// request before serializing anything. No second catalog or permission model.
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
        serde_json::to_string(&selected).ok()?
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
        let text = super::super::schema::text::operation(tool, operation)?;
        return Some(ResourceContents::text(text, uri).with_mime_type(TEXT));
    }
    if let Some(tool) = uri.strip_prefix(OUTPUT_VIEW) {
        if !enabled(tool) {
            return None;
        }
        let view = super::super::schema::output_of(tool)?;
        let text = super::super::schema::text::output(&view);
        return Some(ResourceContents::text(text, uri).with_mime_type(TEXT));
    }
    let reference = REFERENCES.iter().find(|reference| reference.uri == uri)?;
    let body = if uri == TOOL_FLOW_URI && !enabled("clasify") {
        without_scout()
    } else {
        (reference.text)()
    };
    Some(ResourceContents::text(body, reference.uri).with_mime_type(MARKDOWN))
}
