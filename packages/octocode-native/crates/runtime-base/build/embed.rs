//! Tool contract embedding: fingerprint guards, per-tool byte
//! spans, and the `tool_contract.rs` include of the exact bytes read.

use super::tool_gen::{render_listing_roles, render_query_limits, render_tool_ids};
use super::{config_path, inputs, integer, invalid, string};
use serde_json::Value;
use std::collections::BTreeSet;
use std::env;
use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

/// Lines of the generated `tool_types.rs` header that hold its fingerprint.
const TOOL_TYPES_HEADER_LINES: usize = 32;

/// Byte span of every `tools[]` element inside the embedded contract text, in
/// contract (= `ToolId::ALL`) order. The runtime parses only the tool a call
/// touches from its span instead of the whole multi-megabyte contract, the
/// dominant cost of a fresh CLI process. Every span is verified to parse back
/// to exactly its element, so a scanner mistake fails the build.
fn tool_spans(text: &str, tools: &[Value]) -> Result<Vec<(usize, usize)>, Box<dyn Error>> {
    let bytes = text.as_bytes();
    let (mut depth, mut index) = (0usize, 0usize);
    let (mut key, mut in_tools, mut start) = ("", false, 0usize);
    let mut spans = Vec::new();
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                let open = index + 1;
                index = open;
                while bytes[index] != b'"' {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                if depth == 1 {
                    key = &text[open..index];
                }
            }
            b'{' | b'[' => {
                if in_tools && depth == 2 && bytes[index] == b'{' {
                    start = index;
                }
                if depth == 1 && bytes[index] == b'[' && key == "tools" {
                    in_tools = true;
                }
                depth += 1;
            }
            b'}' | b']' => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| invalid("tool contract JSON is unbalanced"))?;
                if in_tools && depth == 2 && bytes[index] == b'}' {
                    spans.push((start, index + 1));
                }
                if in_tools && depth == 1 {
                    in_tools = false;
                }
            }
            _ => {}
        }
        index += 1;
    }
    if spans.len() != tools.len() {
        return Err(invalid(format!(
            "tool contract span scan found {} tools, contract has {}",
            spans.len(),
            tools.len()
        )));
    }
    for (index, ((start, end), tool)) in spans.iter().zip(tools).enumerate() {
        if serde_json::from_str::<Value>(&text[*start..*end])? != *tool {
            return Err(invalid(format!(
                "tool contract span {index} does not parse to tools[{index}]"
            )));
        }
    }
    Ok(spans)
}

/// The CLI presentation parts every command line reads, so a CLI process
/// never parses the whole presentation (its `schema` views) to build its
/// flags: each tool's `name`, `cli` and `selection.cli` as compact JSON, and
/// each tool's `help` as `("name", "help")` Rust tuples.
fn cli_tool_help(presentation: &Value) -> Result<String, Box<dyn Error>> {
    let tools = presentation
        .get("tools")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("cli presentation has no tools[]"))?;
    let mut help = Vec::new();
    for (index, tool) in tools.iter().enumerate() {
        let name = string(
            tool.get("name")
                .ok_or_else(|| invalid(format!("cli presentation tools[{index}] has no name")))?,
            "cli presentation tool name",
        )?;
        if let Some(text) = tool.get("help").and_then(Value::as_str) {
            help.push(format!("({name:?}, {text:?})"));
        }
    }
    Ok(help.join(", "))
}

/// Each tool's trigger as `("name", "when")` Rust tuples: the first sentence
/// of its `<when>` text, for the list a CLI agent chooses a tool from.
fn cli_tool_triggers(presentation: &Value) -> Result<String, Box<dyn Error>> {
    let tools = presentation
        .get("tools")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("cli presentation has no tools[]"))?;
    let mut triggers = Vec::new();
    for tool in tools {
        let (Some(name), Some(description)) = (
            tool.get("name").and_then(Value::as_str),
            tool.pointer("/mcp/description").and_then(Value::as_str),
        ) else {
            return Err(invalid(
                "cli presentation tool lacks name or mcp.description",
            ));
        };
        let when = description
            .strip_prefix("<when>")
            .and_then(|rest| rest.split("</when>").next())
            .unwrap_or(description);
        // A sentence ends at ". " before a word that starts a sentence, so an
        // abbreviation such as "e.g. a body" stays inside it.
        let sentence = when
            .match_indices(". ")
            .find(|(at, _)| !when[at + 2..].trim_start().starts_with(char::is_lowercase))
            .map_or_else(|| when.trim_end_matches('.'), |(at, _)| &when[..at]);
        triggers.push(format!("({name:?}, {sentence:?})"));
    }
    Ok(triggers.join(", "))
}

/// Embeds the tool contract that `@octocodeai/config` generates (its
/// `generate:tool-contract` script is the only generator). Native keeps no copy:
/// regenerating in config is the whole change, and cargo rebuilds from it.
/// Returns the set of wire tool names in `tool-contract.json` so config codegen
/// can cross-check `toolPresets`.
pub(super) fn embed_tool_contract() -> Result<BTreeSet<String>, Box<dyn Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let dir = fs::canonicalize(config_path(&manifest_dir, "contract"))?;
    let file = |name: &str| dir.join(name);
    for name in inputs::CONTRACT_FILES {
        println!("cargo:rerun-if-changed={}", file(name).display());
    }
    // Re-serialize compactly: the source is pretty-printed, and every artifact
    // embeds the full contract. Key order is kept (`preserve_order`), so the
    // spans below are computed on the exact bytes that are embedded.
    let raw_contract_bytes = fs::read(file("tool-contract.json"))?;
    let contract: Value = serde_json::from_slice(&raw_contract_bytes)?;
    let text = serde_json::to_string(&contract)?;
    let tools = contract
        .get("tools")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("tool contract has no tools[]"))?;
    let spans = tool_spans(&text, tools)?;
    let mut tool_names = BTreeSet::new();
    for (index, tool) in tools.iter().enumerate() {
        let name = string(
            tool.get("name")
                .ok_or_else(|| invalid(format!("tool contract tools[{index}] has no name")))?,
            "tool contract tool name",
        )?;
        tool_names.insert(name.to_owned());
    }
    let fingerprint = string(
        contract
            .get("fingerprint")
            .ok_or_else(|| invalid("tool contract has no fingerprint"))?,
        "tool contract fingerprint",
    )?;
    // Required field; native reads nothing else from it.
    integer(
        contract
            .get("contractFormatVersion")
            .ok_or_else(|| invalid("tool contract has no contractFormatVersion"))?,
        "contractFormatVersion",
    )?;
    // All artifacts come from one generator run; a mismatch means a partial or
    // hand edit in octocode-config, so fail the build instead of shipping it.
    // The generator writes the fingerprint in the file's header; only the
    // header is read, never the multi-megabyte type definitions.
    let fingerprint_line =
        format!("pub const TOOL_TYPES_CONTRACT_FINGERPRINT: &str = \"{fingerprint}\";");
    let header = BufReader::new(fs::File::open(file("tool_types.rs"))?)
        .lines()
        .take(TOOL_TYPES_HEADER_LINES)
        .collect::<Result<Vec<_>, _>>()?;
    if !header.contains(&fingerprint_line) {
        return Err(invalid(
            "octocode-config contract/tool_types.rs was generated from a different contract; run `yarn workspace @octocodeai/config generate:tool-contract`",
        ));
    }
    let base_fingerprint_line =
        format!("// Source: @octocodeai/octocode-core Zod contract {fingerprint}.");
    let base_header = BufReader::new(fs::File::open(file("tool_types_base.rs"))?)
        .lines()
        .take(TOOL_TYPES_HEADER_LINES)
        .collect::<Result<Vec<_>, _>>()?;
    if !base_header.contains(&base_fingerprint_line) {
        return Err(invalid(
            "octocode-config contract/tool_types_base.rs was generated from a different contract; run `yarn workspace @octocodeai/config generate:tool-contract`",
        ));
    }
    // CLI discovery content (`schema`, `<tool> --help`) is projected from the
    // same core contract; a different fingerprint means a partial regeneration.
    let presentation_text = fs::read_to_string(file("cli-presentation.json"))?;
    let presentation: Value = serde_json::from_str(&presentation_text)?;
    if presentation.get("fingerprint").and_then(Value::as_str) != Some(fingerprint) {
        return Err(invalid(
            "octocode-config contract/cli-presentation.json does not match tool-contract.json; run `yarn workspace @octocodeai/config generate:tool-contract`",
        ));
    }
    let cli_help = cli_tool_help(&presentation)?;
    let cli_triggers = cli_tool_triggers(&presentation)?;
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    fs::write(out_dir.join("tool_ids.rs"), render_tool_ids(&contract)?)?;
    fs::write(
        out_dir.join("query_limits.rs"),
        render_query_limits(&contract)?,
    )?;
    fs::write(
        out_dir.join("listing_roles.rs"),
        render_listing_roles(&contract)?,
    )?;
    // Embed the exact bytes read above: spans and fingerprint come from this
    // read, so a regeneration racing the build cannot pair them with newer
    // text that `include_str!` of the source file would pick up.
    fs::write(out_dir.join("tool-contract.json"), &text)?;
    fs::write(out_dir.join("cli-presentation.json"), &presentation_text)?;
    fs::copy(
        file("contract-fixtures.json"),
        out_dir.join("contract-fixtures.json"),
    )?;
    let include = |name: &str| {
        format!(
            "include_str!({:?})",
            out_dir.join(name).display().to_string()
        )
    };
    let output = format!(
        "// @generated by crates/runtime-base/build.rs from packages/octocode-config/contract/.\n\
         pub const CONTRACT_JSON: &str = {};\n\
         /// Byte span of each `tools[]` element in `CONTRACT_JSON`, in `ToolId::ALL` order.\n\
         pub const CONTRACT_TOOL_SPANS: [(usize, usize); {}] = [{}];\n\
         /// CLI discovery content projected from the same contract by octocode-config.\n\
         pub const CLI_PRESENTATION_JSON: &str = {};\n\
         /// Each presentation tool's `<tool> --help` section, by name.\n\
         pub const CLI_TOOL_HELP: &[(&str, &str)] = &[{}];\n\
         /// When to use each presentation tool, by name.\n\
         pub const CLI_TOOL_TRIGGERS: &[(&str, &str)] = &[{cli_triggers}];\n\
         // Read only by tests: contract-ownership and fixture-replay checks\n\
         // (the fixtures also by the tests of the crates above, `test-support`).\n\
         #[cfg(any(test, feature = \"test-support\"))]\n\
          pub const CONTRACT_FIXTURES_JSON: &str = {};\n",
        include("tool-contract.json"),
        spans.len(),
        spans
            .iter()
            .map(|(start, end)| format!("({start}, {end})"))
            .collect::<Vec<_>>()
            .join(", "),
        include("cli-presentation.json"),
        cli_help,
        include("contract-fixtures.json"),
    );
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("tool_contract.rs"),
        output,
    )?;
    Ok(tool_names)
}
