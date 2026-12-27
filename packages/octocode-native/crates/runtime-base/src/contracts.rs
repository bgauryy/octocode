//! Generated public tool contracts and transport-neutral input preparation.

pub mod envelope;
mod field_effects;
mod foreign_words;
pub(crate) mod generated;
mod instructions;
mod issue;
pub mod listing_roles;
mod normalize;
mod prepare;
mod private_state;
pub mod query_limits;
pub mod rg_command;
pub mod text_query;
pub use normalize::{BesideCursor, drop_unopened_page_size, normalized_input, read_beside_cursor};
pub use private_state::{BRIEF_FIELDS, state_fields};
pub(crate) mod output_fields;
mod schema_facts;
pub mod security;
mod shared_scope;
#[cfg(test)]
pub(crate) mod undeclared;
mod validate;
pub use instructions::{compose_discovery, compose_for_storage, compose_instructions};
use octocode_contract_types::ErrorCode;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use validate::pattern_matches;
pub use validate::{
    format_input_error, levenshtein, tool_error, validate, validate_output, validate_query,
};

pub use issue::{ContractValidationError, NOTE_RULE_PREFIX, ValidationIssue};

use crate::id::ToolId;
pub(crate) use schema_facts::{
    additional_schemas, child_schemas, item_schemas, property_names, property_order,
    property_schemas, required_sets, resolve_ref,
};
pub use schema_facts::{
    query_declares, query_schema_max, query_schema_number, query_schema_value, schema_keyword,
    text_field,
};
pub use validate::validate_output_in_place;
#[cfg(any(test, feature = "test-support"))]
pub use validate::validate_saved;

/// Embedded contracts are immutable across runtime handles and requests.
pub fn parsed_contract() -> Result<&'static serde_json::Value, &'static str> {
    CONTRACT
        .get_or_init(|| serde_json::from_str(contract_json()).map_err(|error| error.to_string()))
        .as_ref()
        .map_err(String::as_str)
}

static CONTRACT: std::sync::OnceLock<Result<serde_json::Value, String>> =
    std::sync::OnceLock::new();

/// A recovery notice of classified results, authored once in core
/// (`classificationNotices.<key>`); empty only if the embedded contract
/// lacks it, which the contract tests rule out.
pub fn classification_notice(key: &str) -> &'static str {
    generated::CLASSIFICATION_NOTICES
        .iter()
        .find_map(|&(k, text)| (k == key).then_some(text))
        .unwrap_or_default()
}

/// Every `partialReasons` value and what it means, authored once in core and
/// served only by the output reference: a response carries the code alone.
pub fn partial_reasons() -> Option<&'static serde_json::Value> {
    parsed_contract().ok()?.get("partialReasons")
}

/// [`partial_reasons`] less every reason `tool` never emits: what the
/// output reference of `tool` serves.
pub fn partial_reasons_of(tool: ToolId) -> Option<serde_json::Value> {
    let all = partial_reasons()?.as_object()?;
    Some(serde_json::Value::Object(
        output_fields::partial_reasons::emitted_by(tool, all),
    ))
}

/// One tool's contract entry (`tools[i]`), parsed on first use from its
/// build-verified span of the embedded contract. A tool call touches one tool,
/// so a fresh process parses that entry (~100 KB) instead of the whole
/// multi-megabyte contract — the dominant cost of a short-lived CLI call.
/// Reuses the full parse when something (catalog, scheme) already forced it.
pub fn tool_contract(tool: ToolId) -> Result<&'static serde_json::Value, &'static str> {
    static TOOLS: [std::sync::OnceLock<Result<serde_json::Value, String>>; ToolId::ALL.len()] =
        [const { std::sync::OnceLock::new() }; ToolId::ALL.len()];
    let index = tool.index();
    if let Some(Ok(contract)) = CONTRACT.get() {
        return contract["tools"]
            .get(index)
            .ok_or("tool is not in the embedded contract");
    }
    TOOLS[index]
        .get_or_init(|| {
            let (start, end) = generated::CONTRACT_TOOL_SPANS[index];
            contract_json()
                .get(start..end)
                .ok_or_else(|| "tool span is outside the embedded contract".to_owned())
                .and_then(|text| serde_json::from_str(text).map_err(|error| error.to_string()))
        })
        .as_ref()
        .map_err(String::as_str)
}

/// The embedded tool contract by wire name; `None` for a name the contract lacks.
pub fn tool_contract_named(name: &str) -> Option<Result<&'static serde_json::Value, &'static str>> {
    ToolId::from_name(name).map(tool_contract)
}

/// One root `$defs` entry from `CONTRACT_JSON`, parsed on first use from its
/// build-verified byte span so cold tool calls parse only the definitions they
/// touch instead of the entire 600+ KB contract.
pub(crate) fn contract_def(name: &str) -> Option<&'static serde_json::Value> {
    static DEFS: [std::sync::OnceLock<Result<serde_json::Value, String>>;
        generated::CONTRACT_DEF_SPANS.len()] =
        [const { std::sync::OnceLock::new() }; generated::CONTRACT_DEF_SPANS.len()];
    if let Some(Ok(contract)) = CONTRACT.get() {
        return contract.get("$defs")?.get(name);
    }
    let index = generated::CONTRACT_DEF_SPANS
        .binary_search_by_key(&name, |&(key, _, _)| key)
        .ok()?;
    DEFS[index]
        .get_or_init(|| {
            let (_, start, end) = generated::CONTRACT_DEF_SPANS[index];
            contract_json()
                .get(start..end)
                .ok_or_else(|| "def span is outside the embedded contract".to_owned())
                .and_then(|text| serde_json::from_str(text).map_err(|error| error.to_string()))
        })
        .as_ref()
        .ok()
}

/// Raw JSON slice of `contract.security` from its build-verified byte span.
pub(crate) fn contract_security_json() -> Result<&'static str, &'static str> {
    let (start, end) = generated::CONTRACT_SECURITY_SPAN;
    contract_json()
        .get(start..end)
        .ok_or("security span is outside the embedded contract")
}

/// Declared collection continuation channels for `tool`, O(1) by `ToolId::index()`.
pub(crate) fn tool_continuation_collections(tool: ToolId) -> &'static [&'static str] {
    generated::TOOL_CONTINUATION_COLLECTIONS[tool.index()]
}

/// Declared linear row continuation channels for `tool`, O(1) by `ToolId::index()`.
pub(crate) fn tool_linear_row_channels(tool: ToolId) -> &'static [&'static str] {
    generated::TOOL_LINEAR_ROW_CHANNELS[tool.index()]
}

/// Build-extracted `(id, tool_field, query_field)` `x-toolQuery` rules.
pub(crate) fn tool_query_rules() -> &'static [(&'static str, &'static str, &'static str)] {
    generated::TOOL_QUERY_RULES
}

/// How many `queries` rows one call of `tool` carries (its schema's
/// `maxItems`); `None` when the contract states no limit.
pub fn batch_limit(tool: ToolId) -> Option<usize> {
    let input = &tool_contract(tool).ok()?["inputSchema"];
    schema_facts::property_schemas(input, &input["$defs"], "queries")
        .into_iter()
        .find_map(|queries| {
            schema_facts::schema_keyword(queries, &input["$defs"], "maxItems")?.as_u64()
        })
        .and_then(|maximum| usize::try_from(maximum).ok())
}

fn row_schema_declares_id(tool_name: &str) -> bool {
    let Ok(id) = ToolId::from_name(tool_name).ok_or(()) else {
        return false;
    };
    let Ok(contract) = tool_contract(id) else {
        return false;
    };
    let output = &contract["outputSchema"];
    let branches = output
        .get("anyOf")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(output));
    branches.iter().any(|branch| {
        branch
            .get("properties")
            .and_then(|p| p.get("results"))
            .and_then(|r| r.get("items"))
            .and_then(|i| i.get("properties"))
            .and_then(serde_json::Value::as_object)
            .is_some_and(|props| props.contains_key("id"))
    })
}

/// Replace contract-violating result rows with row-level
/// `outputContractViolation` errors so one drifting emitter cannot discard a
/// batch's healthy rows. Returns the patched envelope only when every issue
/// maps to a result row and the patched envelope itself validates; envelope-
/// level violations return `None` and the caller keeps the whole-call failure.
#[cfg(test)]
pub(crate) fn isolate_row_violations(
    tool_name: &str,
    output: &serde_json::Value,
    error: &ContractValidationError,
) -> Option<serde_json::Value> {
    isolate_row_violations_with(tool_name, output, error, |_| {})
}

pub(crate) fn isolate_row_violations_with(
    tool_name: &str,
    output: &serde_json::Value,
    error: &ContractValidationError,
    mut prepare_error_data: impl FnMut(&mut serde_json::Value),
) -> Option<serde_json::Value> {
    let mut row_issues: std::collections::BTreeMap<usize, Vec<String>> =
        std::collections::BTreeMap::new();
    for issue in &error.issues {
        let index = match (issue.path.first().map(String::as_str), issue.path.get(1)) {
            (Some("results"), Some(second)) => second.parse::<usize>().ok()?,
            _ => return None,
        };
        row_issues.entry(index).or_default().push(format!(
            "{}: {}",
            issue.path.get(2..).unwrap_or_default().join("."),
            issue.message
        ));
    }
    if row_issues.is_empty() {
        return None;
    }
    let keep_id = row_schema_declares_id(tool_name);
    let mut patched = output.clone();
    let rows = patched.get_mut("results")?.as_array_mut()?;
    for (index, issues) in &row_issues {
        let row = rows.get_mut(*index)?;
        let row_index = row
            .get("index")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(*index as u64);
        let row_id = keep_id
            .then(|| {
                row.get("id")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            })
            .flatten();
        let mut data = serde_json::json!({
            "error": format!(
                "Row output violated the {tool_name} contract and was withheld: {}",
                issues.join("; ")
            ),
            "errorCode": ErrorCode::OutputContractViolation,
        });
        prepare_error_data(&mut data);
        let mut rebuilt = serde_json::Map::new();
        rebuilt.insert("index".into(), serde_json::Value::from(row_index));
        if let Some(id) = row_id {
            rebuilt.insert("id".into(), serde_json::Value::String(id));
        }
        rebuilt.insert("status".into(), serde_json::Value::String("error".into()));
        rebuilt.insert("data".into(), data);
        *row = serde_json::Value::Object(rebuilt);
    }
    validate_output_in_place(tool_name, &mut patched).ok()?;
    Some(patched)
}

/// One row of a validated batch: its validated query, or its own issues.
pub(crate) type RowValidation = Result<serde_json::Value, ContractValidationError>;

/// Validate a fresh-query envelope once and isolate its invalid rows, so
/// valid rows can still execute. Rejected rows carry issue paths at their
/// original index. Isolation does not apply, and the whole call fails with
/// every issue, for a malformed envelope shape, every row invalid, or an envelope
/// issue, including the original batch size.
pub fn prepare_rows(
    tool_name: &str,
    input: serde_json::Value,
) -> Result<Vec<RowValidation>, ContractValidationError> {
    prepare_rows_from(tool_name, input, text_query::Caller::Agent)
}

/// Validate a complete request restored from the issued-cursor store.
pub fn prepare_saved_rows(
    tool_name: &str,
    input: serde_json::Value,
) -> Result<Vec<RowValidation>, ContractValidationError> {
    prepare_rows_from(tool_name, input, text_query::Caller::Saved)
}

fn prepare_rows_from(
    tool_name: &str,
    input: serde_json::Value,
    caller: text_query::Caller,
) -> Result<Vec<RowValidation>, ContractValidationError> {
    let issues = prepare::envelope_issues(tool_name, &input, caller == text_query::Caller::Saved);
    if !issues.is_empty() {
        return Err(ContractValidationError { issues });
    }
    let (mut validated, batch) = validate::validate_batch(tool_name, input, caller)?;
    let rows = match validated.get_mut("queries") {
        Some(serde_json::Value::Array(rows)) => std::mem::take(rows),
        _ => Vec::new(),
    };
    let failed = batch
        .rows
        .iter()
        .filter(|issues| !issues.is_empty())
        .count();
    let whole = |batch: validate::BatchIssues| {
        let mut issues: Vec<_> = batch
            .rows
            .into_iter()
            .flatten()
            .chain(batch.envelope)
            .collect();
        issues.dedup();
        // A request that mixes forms is read as no form: that leads, and
        // the row issues of the form it was not are the details.
        issues
            .sort_by_key(|issue| !(issue.rule_id == "schema.union-mixed" && issue.path.is_empty()));
        ContractValidationError { issues }
    };
    if failed == 0 && batch.envelope.is_empty() {
        return Ok(rows.into_iter().map(Ok).collect());
    }
    if failed == 0 || failed == rows.len() || !batch.envelope.is_empty() {
        return Err(whole(batch));
    }
    Ok(rows
        .into_iter()
        .zip(batch.rows)
        .enumerate()
        .map(|(index, (row, mut issues))| {
            if issues.is_empty() {
                return Ok(row);
            }
            for issue in &mut issues {
                if issue.path.first().map(String::as_str) != Some("queries") {
                    issue
                        .path
                        .splice(0..0, ["queries".to_owned(), index.to_string()]);
                }
            }
            Err(ContractValidationError { issues })
        })
        .collect())
}

/// Validate a runtime-built continuation row, including its core-declared private progress.
pub fn validate_built_query(
    tool_name: &str,
    row: serde_json::Value,
) -> Result<serde_json::Value, ContractValidationError> {
    validate::validate_saved_query(tool_name, row)
}

/// Canonical generated contract JSON used by adapters for registration.
#[must_use]
pub const fn contract_json() -> &'static str {
    generated::CONTRACT_JSON
}

static PRESENTATION: std::sync::OnceLock<Result<serde_json::Value, String>> =
    std::sync::OnceLock::new();
static MCP_PRESENTATION: std::sync::OnceLock<Result<serde_json::Value, String>> =
    std::sync::OnceLock::new();

/// The stable pre-discovery hint, without loading any schemas.
pub fn research_routing(listed: &[&str]) -> String {
    let mut hint = String::new();
    for (name, text) in generated::ROUTING_HINTS {
        if listed.contains(name) {
            if hint.is_empty() {
                hint.push_str(generated::ROUTING_LEAD);
                hint.push(' ');
            } else {
                hint.push_str(", ");
            }
            hint.push_str(text);
        }
    }
    if !hint.is_empty() {
        hint.push('.');
    }
    hint
}

/// CLI discovery content (`schema` views, `<tool> --help` sections), parsed
/// on first use. Built from the same contract; the build checks the fingerprint.
pub fn cli_presentation() -> Result<&'static serde_json::Value, &'static str> {
    PRESENTATION
        .get_or_init(|| {
            let mut value: serde_json::Value =
                serde_json::from_str(generated::CLI_PRESENTATION_JSON)
                    .map_err(|error| error.to_string())?;
            if let Some(tools) = value
                .get_mut("tools")
                .and_then(serde_json::Value::as_array_mut)
            {
                for tool in tools {
                    let Some(object) = tool.as_object_mut() else {
                        continue;
                    };
                    let Some(name) = object
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                    else {
                        continue;
                    };
                    if let Some(short) = cli_tool_short_help(&name) {
                        object.insert(
                            "shortHelp".to_owned(),
                            serde_json::Value::String(short.to_owned()),
                        );
                    }
                    if let Some(help) = cli_tool_help(&name) {
                        object.insert(
                            "help".to_owned(),
                            serde_json::Value::String(help.to_owned()),
                        );
                    }
                }
            }
            Ok(value)
        })
        .as_ref()
        .map_err(String::as_str)
}

/// The MCP server's slice of [`cli_presentation`] (`instructions` plus each
/// tool's `name` and `mcp` definition), parsed from build-verified byte spans
/// (~50 KB) so cold MCP `initialize` + `tools/list` never parses the 900 KB
/// CLI schema views. Reuses [`cli_presentation`] if already initialized.
pub fn mcp_presentation() -> Result<&'static serde_json::Value, &'static str> {
    if let Some(Ok(full)) = PRESENTATION.get() {
        return Ok(full);
    }
    MCP_PRESENTATION
        .get_or_init(|| mcp_presentation_for(|_| true).map_err(|error| error.to_string()))
        .as_ref()
        .map_err(String::as_str)
}

/// Parse only the definitions this session can list, even if a different
/// session already opened the full catalog. The temporary document can be
/// dropped as soon as the adapter has composed its listing.
pub fn mcp_presentation_for(listed: impl Fn(&str) -> bool) -> std::io::Result<serde_json::Value> {
    let text = generated::CLI_PRESENTATION_JSON;
    let (inst_start, inst_end) = generated::CLI_PRESENTATION_INSTRUCTIONS_SPAN;
    let instructions = text
        .get(inst_start..inst_end)
        .ok_or_else(|| std::io::Error::other("invalid instructions span"))?;
    let instructions = serde_json::from_str(instructions)?;
    let mut tools = Vec::new();
    for &(name, start, end) in generated::CLI_PRESENTATION_MCP_SPANS {
        if !listed(name) {
            continue;
        }
        let slice = text
            .get(start..end)
            .ok_or_else(|| std::io::Error::other(format!("invalid {name} MCP span")))?;
        let mcp = serde_json::from_str(slice)?;
        let mut entry = serde_json::Map::with_capacity(2);
        entry.insert("name".into(), serde_json::Value::String(name.into()));
        entry.insert("mcp".into(), mcp);
        tools.push(serde_json::Value::Object(entry));
    }
    let mut root = serde_json::Map::with_capacity(2);
    root.insert("instructions".into(), instructions);
    root.insert("tools".into(), serde_json::Value::Array(tools));
    Ok(serde_json::Value::Object(root))
}

/// Resource discovery needs four descriptions, not the full CLI schema views.
#[must_use]
pub fn resource_description(name: &str) -> Option<&'static str> {
    tool_text(generated::RESOURCE_DESCRIPTIONS, name)
}

/// The input schema `tool` publishes: its properties keep the order core
/// declares them in, which the tool contract's own schemas list by name.
/// Parsed per tool from its build-verified `mcp` span (~3 KB) so single-tool
/// CLI calls never parse the full CLI presentation.
pub(crate) fn published_input_schema(tool: ToolId) -> Option<&'static serde_json::Value> {
    static INPUT_SCHEMAS: [std::sync::OnceLock<Option<serde_json::Value>>; ToolId::ALL.len()] =
        [const { std::sync::OnceLock::new() }; ToolId::ALL.len()];
    if let Some(Ok(full)) = PRESENTATION.get() {
        let entry = full["tools"]
            .as_array()?
            .iter()
            .find(|entry| entry["name"] == tool.as_str())?;
        return Some(&entry["mcp"]["inputSchema"]);
    }
    if let Some(Ok(mcp)) = MCP_PRESENTATION.get() {
        let entry = mcp["tools"]
            .as_array()?
            .iter()
            .find(|entry| entry["name"] == tool.as_str())?;
        return Some(&entry["mcp"]["inputSchema"]);
    }
    INPUT_SCHEMAS[tool.index()]
        .get_or_init(|| {
            let &(_, start, end) = generated::CLI_PRESENTATION_MCP_SPANS
                .iter()
                .find(|&&(name, _, _)| name == tool.as_str())?;
            let slice = generated::CLI_PRESENTATION_JSON.get(start..end)?;
            let mut mcp: serde_json::Value = serde_json::from_str(slice).ok()?;
            mcp.get_mut("inputSchema").map(serde_json::Value::take)
        })
        .as_ref()
}

/// `input` as the runtime runs it: the lenient readings its schema gives
/// applied before validation (`exclude: "x"` becomes `["x"]`, a bare row is
/// wrapped in `queries`), and a row written as its tool's one command read
/// as the query the command states. A caller that describes a finished
/// call, such as the CLI's text output, reads this rather than what was
/// sent.
#[must_use]
pub fn input_as_run(tool_name: &str, input: serde_json::Value) -> serde_json::Value {
    let mut input = normalized_input(tool_name, input).0;
    if let Some(tool) = crate::id::ToolId::from_name(tool_name) {
        text_query::read_input(tool, &mut input);
    }
    input
}

fn tool_text(table: &[(&str, &'static str)], name: &str) -> Option<&'static str> {
    table
        .iter()
        .find(|(tool, _)| *tool == name)
        .map(|(_, text)| *text)
}

/// All examples and requirements for `<tool> --help`.
#[must_use]
pub fn cli_tool_help(name: &str) -> Option<&'static str> {
    tool_text(generated::CLI_TOOL_HELP, name)
}

/// One example and the field reference for `<tool> -h`.
#[must_use]
pub fn cli_tool_short_help(name: &str) -> Option<&'static str> {
    tool_text(generated::CLI_TOOL_SHORT_HELP, name)
}

/// When to use the tool `name`: the first sentence of its `<when>` text.
#[must_use]
pub fn cli_tool_trigger(name: &str) -> Option<&'static str> {
    tool_text(generated::CLI_TOOL_TRIGGERS, name)
}

#[cfg(test)]
mod contract_owner_tests;
