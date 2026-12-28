//! Tool contract embedding: fingerprint guards, per-tool byte
//! spans, and the `tool_contract.rs` include of the exact bytes read.

use super::tool_gen::{render_listing_roles, render_query_limits, render_tool_ids};
use super::{config_path, inputs, integer, invalid, string};

#[path = "embed_spans.rs"]
mod embed_spans;
use embed_spans::{
    all_object_field_spans, expr_in_presentation, render_classification_notices,
    render_continuation_tables, render_tool_query_rules,
};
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

/// Byte span of top-level field `field_name` inside a compact JSON object,
/// verified to parse back to `expected`.
fn object_field_span(
    object_text: &str,
    field_name: &str,
    expected: &Value,
    label: &str,
) -> Result<(usize, usize), Box<dyn Error>> {
    let bytes = object_text.as_bytes();
    let (mut depth, mut index) = (0usize, 0usize);
    let (mut current_key, mut after_colon) = ("", false);
    let mut target_start: Option<usize> = None;
    let mut found: Option<(usize, usize)> = None;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                let open = index + 1;
                index = open;
                while index < bytes.len() && bytes[index] != b'"' {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                if depth == 1 {
                    if !after_colon {
                        current_key = &object_text[open..index];
                    } else if current_key == field_name && target_start.is_none() {
                        found = Some((open - 1, index + 1));
                        after_colon = false;
                    } else {
                        after_colon = false;
                    }
                }
            }
            b':' if depth == 1 => {
                after_colon = true;
            }
            b',' if depth == 1 => {
                after_colon = false;
            }
            b'{' | b'[' => {
                if depth == 1 && after_colon && current_key == field_name {
                    target_start = Some(index);
                }
                depth += 1;
            }
            b'}' | b']' => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| invalid(format!("{label} JSON is unbalanced")))?;
                if depth == 1 {
                    if let Some(start) = target_start.take() {
                        found = Some((start, index + 1));
                    }
                    after_colon = false;
                }
            }
            _ => {}
        }
        index += 1;
    }
    let (start, end) =
        found.ok_or_else(|| invalid(format!("{label} lacks field {field_name:?}")))?;
    if serde_json::from_str::<Value>(&object_text[start..end])? != *expected {
        return Err(invalid(format!(
            "{label} span for {field_name:?} does not parse back to expected value"
        )));
    }
    Ok((start, end))
}

/// `(name, start, end)` spans of each presentation tool's `mcp` object inside
/// compact `presentation_text`.
fn presentation_mcp_spans(
    presentation_text: &str,
    presentation: &Value,
) -> Result<String, Box<dyn Error>> {
    let tools = presentation
        .get("tools")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("cli presentation has no tools[]"))?;
    let spans = tool_spans(presentation_text, tools)?;
    let mut out = Vec::with_capacity(tools.len());
    for (index, ((t_start, t_end), tool)) in spans.iter().zip(tools).enumerate() {
        let name = string(
            tool.get("name")
                .ok_or_else(|| invalid(format!("cli presentation tools[{index}] has no name")))?,
            "cli presentation tool name",
        )?;
        let mcp = tool
            .get("mcp")
            .ok_or_else(|| invalid(format!("cli presentation tools[{index}] has no mcp")))?;
        let (rel_start, rel_end) = object_field_span(
            &presentation_text[*t_start..*t_end],
            "mcp",
            mcp,
            "cli presentation tool",
        )?;
        let name_expr = expr_in_presentation(presentation_text, name);
        out.push(format!(
            "({name_expr}, {}, {})",
            t_start + rel_start,
            t_start + rel_end
        ));
    }
    Ok(out.join(", "))
}

/// Project the generated strings into static tables, slicing directly into
/// `presentation_text` whenever the UTF-8 bytes appear verbatim.
fn cli_tool_text(
    presentation: &Value,
    key: &str,
    presentation_text: &str,
) -> Result<String, Box<dyn Error>> {
    let tools = presentation["tools"]
        .as_array()
        .ok_or_else(|| invalid("cli presentation has no tools[]"))?;
    let mut rows = Vec::with_capacity(tools.len());
    for tool in tools {
        let name = string(&tool["name"], "cli presentation tool name")?;
        let text = string(&tool[key], &format!("cli presentation {name}.{key}"))?;
        rows.push(format!(
            "({}, {})",
            expr_in_presentation(presentation_text, name),
            expr_in_presentation(presentation_text, text),
        ));
    }
    Ok(rows.join(", "))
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
    let defs_value = contract
        .get("$defs")
        .ok_or_else(|| invalid("tool contract has no $defs"))?;
    let defs_map = defs_value
        .as_object()
        .ok_or_else(|| invalid("tool contract $defs is not an object"))?;
    let (defs_start, defs_end) = object_field_span(&text, "$defs", defs_value, "tool contract")?;
    let mut def_spans =
        all_object_field_spans(&text[defs_start..defs_end], defs_map, defs_start, "$defs")?;
    def_spans.sort_by(|left, right| left.0.cmp(&right.0));
    let def_spans_code = def_spans
        .iter()
        .map(|(key, start, end)| format!("({key:?}, {start}, {end})"))
        .collect::<Vec<_>>()
        .join(", ");
    let security_value = contract
        .get("security")
        .ok_or_else(|| invalid("tool contract has no security"))?;
    let (sec_start, sec_end) =
        object_field_span(&text, "security", security_value, "tool contract")?;
    let (continuation_collections, linear_row_channels) =
        render_continuation_tables(&contract, tools)?;
    let classification_notices = render_classification_notices(&contract)?;
    let tool_query_rules = render_tool_query_rules(&contract);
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
    // Re-serialize compactly so embedded `.rodata` drops indentation whitespace
    // and byte spans below match the exact embedded bytes.
    let raw_presentation_bytes = fs::read(file("cli-presentation.json"))?;
    let mut presentation: Value = serde_json::from_slice(&raw_presentation_bytes)?;
    if presentation.get("fingerprint").and_then(Value::as_str) != Some(fingerprint) {
        return Err(invalid(
            "octocode-config contract/cli-presentation.json does not match tool-contract.json; run `yarn workspace @octocodeai/config generate:tool-contract`",
        ));
    }
    // Extract help and shortHelp before compacting CLI_PRESENTATION_JSON so
    // ~44 KB of multi-line help text is stored once in CLI_TOOL_HELP /
    // CLI_TOOL_SHORT_HELP rather than duplicated JSON-escaped in CLI_PRESENTATION_JSON.
    // `cli_presentation()` re-attaches both fields when parsed.
    let cli_help_raw: Vec<(String, String)> = presentation["tools"]
        .as_array()
        .ok_or_else(|| invalid("cli presentation has no tools[]"))?
        .iter()
        .map(|tool| {
            Ok((
                string(&tool["name"], "cli presentation tool name")?.to_owned(),
                string(&tool["help"], "cli presentation help")?.to_owned(),
            ))
        })
        .collect::<Result<_, Box<dyn Error>>>()?;
    let short_help_raw: Vec<(String, String)> = presentation["tools"]
        .as_array()
        .ok_or_else(|| invalid("cli presentation has no tools[]"))?
        .iter()
        .map(|tool| {
            Ok((
                string(&tool["name"], "cli presentation tool name")?.to_owned(),
                string(&tool["shortHelp"], "cli presentation shortHelp")?.to_owned(),
            ))
        })
        .collect::<Result<_, Box<dyn Error>>>()?;
    if let Some(tools_mut) = presentation.get_mut("tools").and_then(Value::as_array_mut) {
        for tool in tools_mut {
            if let Some(obj) = tool.as_object_mut() {
                obj.swap_remove("help");
                obj.swap_remove("shortHelp");
            }
        }
    }
    let presentation_text = serde_json::to_string(&presentation)?;
    let instructions_value = presentation
        .get("instructions")
        .ok_or_else(|| invalid("cli presentation has no instructions"))?;
    let (inst_start, inst_end) = object_field_span(
        &presentation_text,
        "instructions",
        instructions_value,
        "cli presentation",
    )?;
    let mcp_spans = presentation_mcp_spans(&presentation_text, &presentation)?;
    let routing = &presentation["researchRouting"];
    let lead = expr_in_presentation(
        &presentation_text,
        string(&routing["lead"], "routing lead")?,
    );
    let routes = routing["routes"]
        .as_array()
        .ok_or_else(|| invalid("missing research routes"))?;
    let mut hints = Vec::with_capacity(routes.len());
    for route in routes {
        let name = expr_in_presentation(&presentation_text, string(&route["name"], "route name")?);
        let route_text =
            expr_in_presentation(&presentation_text, string(&route["text"], "route text")?);
        hints.push(format!("({name}, {route_text})"));
    }
    let hints = hints.join(", ");
    let resources = presentation["agentText"]["resources"]
        .as_object()
        .ok_or_else(|| invalid("missing agentText.resources"))?;
    let mut descriptions = Vec::with_capacity(resources.len());
    for (name, value) in resources {
        let name_expr = expr_in_presentation(&presentation_text, name);
        let description =
            expr_in_presentation(&presentation_text, string(value, "resource description")?);
        descriptions.push(format!("({name_expr}, {description})"));
    }
    let descriptions = descriptions.join(", ");
    let cli_help = cli_help_raw
        .iter()
        .map(|(name, help)| {
            format!(
                "({}, {help:?})",
                expr_in_presentation(&presentation_text, name)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let short_help = short_help_raw
        .iter()
        .map(|(name, help)| {
            format!(
                "({}, {help:?})",
                expr_in_presentation(&presentation_text, name)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let cli_triggers = cli_tool_text(&presentation, "summary", &presentation_text)?;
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
    // A const &str alone can duplicate its entire literal across codegen units.
    // Give each byte array one address, keeping the existing const slices and
    // validating UTF-8 at compile time with no decoding on the request path.
    let document = |name: &str, file: &str, len: usize| {
        let path = out_dir.join(file);
        format!(
            "static {name}_BYTES: [u8; {len}] = *include_bytes!({path:?});\n\
             pub const {name}: &str = match std::str::from_utf8(&{name}_BYTES) {{\n\
                 Ok(text) => text,\n\
                 #[expect(clippy::unreachable, reason = \"compile-time check of the JSON written as UTF-8 by this build script\")]\n\
                 Err(_) => unreachable!(),\n\
             }};"
        )
    };
    let output = format!(
        "// @generated by crates/runtime-base/build.rs from packages/octocode-config/contract/.\n\
         const fn present_slice(start: usize, end: usize) -> &'static str {{\n\
             CLI_PRESENTATION_JSON.split_at(end).0.split_at(start).1\n\
         }}\n\
         {}\n\
         /// Byte span of each `tools[]` element in `CONTRACT_JSON`, in `ToolId::ALL` order.\n\
         pub const CONTRACT_TOOL_SPANS: [(usize, usize); {}] = [{}];\n\
         /// Sorted `(name, start, end)` byte spans of `$defs` entries in `CONTRACT_JSON`.\n\
         pub static CONTRACT_DEF_SPANS: [(&str, usize, usize); {}] = [{def_spans_code}];\n\
         /// Byte span of `security` in `CONTRACT_JSON`.\n\
         pub const CONTRACT_SECURITY_SPAN: (usize, usize) = ({sec_start}, {sec_end});\n\
         /// Declared collection continuation channels per tool, in `ToolId::ALL` order.\n\
         pub const TOOL_CONTINUATION_COLLECTIONS: [&[&str]; {}] = [{continuation_collections}];\n\
         /// Declared linear row continuation channels per tool, in `ToolId::ALL` order.\n\
         pub const TOOL_LINEAR_ROW_CHANNELS: [&[&str]; {}] = [{linear_row_channels}];\n\
         pub const CLASSIFICATION_NOTICES: &[(&str, &str)] = &[{classification_notices}];\n\
         pub const TOOL_QUERY_RULES: &[(&str, &str, &str)] = &[{tool_query_rules}];\n\
         /// CLI discovery content projected from the same contract by octocode-config.\n\
         {}\n\
         /// Byte span of `instructions` in `CLI_PRESENTATION_JSON`.\n\
         pub const CLI_PRESENTATION_INSTRUCTIONS_SPAN: (usize, usize) = ({inst_start}, {inst_end});\n\
         /// `(name, start, end)` byte span of each presentation tool's `mcp` object in `CLI_PRESENTATION_JSON`.\n\
         pub const CLI_PRESENTATION_MCP_SPANS: &[(&str, usize, usize)] = &[{mcp_spans}];\n\
         pub const ROUTING_LEAD: &str = {lead};\n\
         pub const ROUTING_HINTS: &[(&str, &str)] = &[{hints}];\n\
         pub const RESOURCE_DESCRIPTIONS: &[(&str, &str)] = &[{descriptions}];\n\
         /// Each presentation tool's `<tool> --help` section, by name.\n\
         pub const CLI_TOOL_HELP: &[(&str, &str)] = &[{}];\n\
         /// Quick reference for each tool's -h.\n\
         pub const CLI_TOOL_SHORT_HELP: &[(&str, &str)] = &[{short_help}];\n\
         /// When to use each presentation tool, by name.\n\
         pub const CLI_TOOL_TRIGGERS: &[(&str, &str)] = &[{cli_triggers}];\n\
         // Read only by tests: contract-ownership and fixture-replay checks\n\
         // (the fixtures also by the tests of the crates above, `test-support`).\n\
         #[cfg(any(test, feature = \"test-support\"))]\n\
          pub const CONTRACT_FIXTURES_JSON: &str = {};\n",
        document("CONTRACT_JSON", "tool-contract.json", text.len()),
        spans.len(),
        spans
            .iter()
            .map(|(start, end)| format!("({start}, {end})"))
            .collect::<Vec<_>>()
            .join(", "),
        def_spans.len(),
        spans.len(),
        spans.len(),
        document(
            "CLI_PRESENTATION_JSON",
            "cli-presentation.json",
            presentation_text.len()
        ),
        cli_help,
        include("contract-fixtures.json"),
    );
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("tool_contract.rs"),
        output,
    )?;
    Ok(tool_names)
}
