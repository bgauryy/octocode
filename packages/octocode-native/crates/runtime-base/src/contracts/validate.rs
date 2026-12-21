mod answers;
#[cfg(test)]
mod canonical_tests;
#[cfg(test)]
mod doc_examples_tests;
#[cfg(test)]
mod example_tests;
mod issues;
mod literals;
mod messages;
#[cfg(test)]
mod numeric_tests;
mod output;
#[cfg(test)]
mod pattern_tests;
mod repair;
#[cfg(test)]
mod repair_tests;
#[cfg(test)]
mod rule_tests;
mod sample;
mod schema;
mod switches;
mod union;
mod written_range;

#[cfg(test)]
pub(crate) use answers::checked_by;
pub(crate) use answers::{Keeping, refused};
pub use issues::levenshtein;
use issues::{internal, issue, query_label, schema_issue, sibling_requirement};
pub(crate) use messages::{FOREIGN_WORDS, named_repository};
pub use messages::{format_input_error, tool_error};
pub use output::validate_output;
pub use output::validate_output_in_place;
pub(crate) use repair::{
    lenient_value, literal_reading, one_item, ordered_pair, queries as repair_queries,
};
/// A value a schema accepts, for tests that send every field of a contract.
#[cfg(test)]
pub(crate) use sample::sample;
pub(crate) use sample::{flag_named, schemas_at};
use schema::validate_input_schema;
pub(crate) use schema::{pattern_matches, tool_query_pair};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt::{Display, Formatter};
pub(crate) use switches::takes;

use super::text_query::{self, Caller};
use crate::id::ToolId;

/// The rule id prefix of an issue that states what other issues cost (a
/// clasify source field dropped widens its read to the whole file) and is
/// no fault of its own: it is said beside them, and the example that
/// repairs the row repairs only the faults, so the caller's own values
/// stand where the note points.
pub const NOTE_RULE_PREFIX: &str = "note.";

impl ValidationIssue {
    /// Whether this issue is a note on other issues ([`NOTE_RULE_PREFIX`]).
    #[must_use]
    pub fn is_note(&self) -> bool {
        self.rule_id.starts_with(NOTE_RULE_PREFIX)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub rule_id: String,
    pub path: Vec<String>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractValidationError {
    pub issues: Vec<ValidationIssue>,
}

impl ContractValidationError {
    fn is_contract_error(&self) -> bool {
        self.issues.iter().any(|issue| {
            issue.rule_id.starts_with("contract.")
                || issue.rule_id.starts_with("schema.unsupported-")
        })
    }
}

impl Display for ContractValidationError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        // Each issue as its repair line reads: where, then what to send.
        for (index, issue) in self.issues.iter().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }
            if !issue.path.is_empty() {
                write!(formatter, "{}: ", issue.path.join("."))?;
            }
            formatter.write_str(&issue.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for ContractValidationError {}

/// The named tool and its embedded contract entry, or the unknown-tool issue.
fn contract_tool(tool_name: &str) -> Result<(ToolId, &'static Value), ContractValidationError> {
    let id = ToolId::from_name(tool_name).ok_or_else(|| {
        issue(
            "contract.unknown-tool",
            vec![],
            format!("Unknown tool: {tool_name}"),
        )
    })?;
    let tool = super::tool_contract(id).map_err(|error| internal(error.to_string()))?;
    Ok((id, tool))
}

/// Validates the canonical input, applying schema defaults and integer number
/// representations before typed decoding.
pub fn validate(tool_name: &str, input: Value) -> Result<Value, ContractValidationError> {
    validate_from(tool_name, input, Caller::Internal)
}

/// [`validate`] of a complete request restored from the issued-cursor store.
#[cfg(any(test, feature = "test-support"))]
pub fn validate_saved(tool_name: &str, input: Value) -> Result<Value, ContractValidationError> {
    validate_from(tool_name, input, Caller::Saved)
}

fn validate_from(
    tool_name: &str,
    input: Value,
    caller: Caller,
) -> Result<Value, ContractValidationError> {
    let (input, batch) = validate_batch(tool_name, input, caller)?;
    batch.verdict().map(|()| input)
}

/// One validation pass's issues: each row's own (paths `queries.<i>.…`, in
/// row order) and the envelope's.
pub(crate) struct BatchIssues {
    pub rows: Vec<Vec<ValidationIssue>>,
    pub envelope: Vec<ValidationIssue>,
}

impl BatchIssues {
    /// Every row's issues, then the envelope's.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.rows.iter().flatten().chain(&self.envelope)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }

    /// The refusal these issues make, each repeated one stated once.
    fn verdict(&self) -> Result<(), ContractValidationError> {
        if self.is_empty() {
            return Ok(());
        }
        let mut issues: Vec<_> = self.iter().cloned().collect();
        issues.dedup();
        Err(ContractValidationError { issues })
    }
}

/// [`validate`] in one pass that keeps each row's issues apart, so a batch
/// isolates its invalid rows without validating any row twice. `Err` is a
/// failure of the contract itself (an unknown tool, a broken rule).
pub(crate) fn validate_batch(
    tool_name: &str,
    mut input: Value,
    caller: Caller,
) -> Result<(Value, BatchIssues), ContractValidationError> {
    #[cfg(test)]
    answers::record_checked(tool_name, &input);
    let saved = caller == Caller::Saved;
    let (id, tool) = contract_tool(tool_name)?;
    if let Err(issue) = super::shared_scope::expand(id, &mut input) {
        return Ok((
            input,
            BatchIssues {
                rows: Vec::new(),
                envelope: vec![*issue],
            },
        ));
    }
    let plan = RowPlan::of(id, tool);
    let mut rows = Vec::new();
    let item_schema = plan.item_schema.as_ref();
    if let Some(queries) = input.get_mut("queries").and_then(Value::as_array_mut) {
        for (index, query) in queries.iter_mut().enumerate() {
            let mut issues = Vec::new();
            let mut path = vec!["queries".to_owned(), index.to_string()];
            if !saved {
                for field in super::state_fields(id) {
                    if query.get(field).is_some() {
                        let mut at = path.clone();
                        at.push(field.clone());
                        issues.push(ValidationIssue {
                            rule_id: "input.private-state".into(),
                            path: at,
                            message: format!(
                                "{field} is private progress; copy the issued cursor from next.*."
                            ),
                            schema: None,
                            received: None,
                        });
                    }
                }
                if !issues.is_empty() {
                    rows.push(issues);
                    continue;
                }
            }
            // A text-query tool's row is checked as the query its text reads as.
            let read = match text_query::read_row(id, query, caller, &path) {
                Ok(read) => read,
                Err(issue) => {
                    rows.push(vec![*issue]);
                    continue;
                }
            };
            let mut parsed =
                validate_input_schema(&tool["querySchema"], &tool["querySchema"], query, &mut path);
            if parsed.is_ok()
                && let Some(item_schema) = item_schema
            {
                parsed = validate_input_schema(&tool["inputSchema"], item_schema, query, &mut path);
            }
            if let Err(error) = parsed {
                if error.is_contract_error() {
                    return Err(error);
                }
                let mut issues = error.issues;
                mark_envelope_fields(id, tool, &mut issues);
                if let text_query::Read::Decoded(field) = read {
                    text_query::as_written(id, field, &path, &mut issues);
                }
                rows.push(issues);
                continue;
            }
            rows.push(issues);
        }
    }
    // The rows were checked above; the envelope pass checks only the
    // envelope (its own fields and the batch size), and reports its issues
    // beside the rows' so one repair can fix every one.
    let envelope = match validate_envelope_with(tool, plan, &mut input) {
        Ok(()) => Vec::new(),
        Err(error) if error.is_contract_error() => return Err(error),
        // The batch limit bounds what a caller sends; saved rows were admitted.
        Err(error) => error
            .issues
            .into_iter()
            .filter(|issue| !(saved && issue.rule_id == "schema.size" && issue.path == ["queries"]))
            .collect(),
    };
    Ok((input, BatchIssues { rows, envelope }))
}

fn validate_envelope_with(
    tool: &Value,
    plan: &RowPlan,
    input: &mut Value,
) -> Result<(), ContractValidationError> {
    let schema = &tool["inputSchema"];
    let mode = if plan.checked_items {
        schema::ValidationMode::Envelope
    } else {
        schema::ValidationMode::Input
    };
    schema::validate_with_mode(
        schema,
        schema,
        schema::ValueSlot::Mut(input),
        &mut Vec::new(),
        mode,
    )
}

/// How one tool's rows validate, decided once from its contract.
struct RowPlan {
    /// The envelope's row schema says more than the query schema: rows
    /// validate against both. Equal schemas (under the same `$defs`) are one
    /// pass.
    item_schema: Option<Value>,
    /// One row contract is shared by all request forms. When branches
    /// disagree, the envelope must still check its selected row schema.
    checked_items: bool,
}

impl RowPlan {
    fn of(id: ToolId, tool: &Value) -> &'static Self {
        static PLANS: [std::sync::OnceLock<RowPlan>; ToolId::ALL.len()] =
            [const { std::sync::OnceLock::new() }; ToolId::ALL.len()];
        PLANS[id.index()].get_or_init(|| Self::derive(tool))
    }

    fn derive(tool: &Value) -> Self {
        let without_marker = |schema: &Value| {
            let mut schema = schema.clone();
            if let Some(fields) = schema.as_object_mut() {
                fields.remove("$schema");
            }
            schema
        };
        let (input, query) = (&tool["inputSchema"], &tool["querySchema"]);
        let mut items = Vec::new();
        for queries in super::schema_facts::property_schemas(input, &input["$defs"], "queries") {
            for item in super::schema_facts::item_schemas(queries, &input["$defs"]) {
                if !items.contains(&item) {
                    items.push(item);
                }
            }
        }
        let item_schema = if let [item] = items.as_slice() {
            (without_marker(item) != without_marker(query)
                || (item.to_string().contains("\"$ref\"") && input["$defs"] != query["$defs"]))
                .then(|| (*item).clone())
        } else {
            // Different envelope branches may impose different row schemas;
            // keep their complete validation instead of intersecting alternatives.
            None
        };
        Self {
            item_schema,
            checked_items: items.len() == 1,
        }
    }
}

/// Marks a row's unknown field that only the envelope takes
/// (`responseChars` in a row) as `envelopeField`: it moves beside `queries`.
fn mark_envelope_fields(id: ToolId, tool: &Value, issues: &mut [ValidationIssue]) {
    let input = &tool["inputSchema"];
    for issue in issues {
        let [queries, _, field] = issue.path.as_slice() else {
            continue;
        };
        if issue.rule_id != "schema.unknown-field"
            || queries != "queries"
            || field == "queries"
            || super::query_declares(id, field)
            || !super::schema_facts::property_names(input, &input["$defs"]).contains(field.as_str())
        {
            continue;
        }
        if let Some(schema) = issue.schema.as_mut().and_then(Value::as_object_mut) {
            schema.insert("envelopeField".into(), Value::Bool(true));
        }
    }
}

/// Validates a single flat query object and returns the validated, defaulted
/// query. Strips the internal `queries.0.` path prefix from error messages so
/// callers see `field` rather than `queries.0.field`.
pub fn validate_query(tool_name: &str, query: Value) -> Result<Value, ContractValidationError> {
    validate_row(tool_name, query, Caller::Internal)
}

/// [`validate_query`] of a row a caller wrote inside another tool's request
/// (a clasify `source.query`): checked as that tool's direct call checks it.
pub(crate) fn validate_written_query(
    tool_name: &str,
    query: Value,
) -> Result<Value, ContractValidationError> {
    validate_row(tool_name, query, Caller::Agent)
}

pub(super) fn validate_saved_query(
    tool_name: &str,
    query: Value,
) -> Result<Value, ContractValidationError> {
    validate_row(tool_name, query, Caller::Saved)
}

fn validate_row(
    tool_name: &str,
    query: Value,
    caller: Caller,
) -> Result<Value, ContractValidationError> {
    let wrapped = serde_json::json!({ "queries": [query] });
    let mut validated = validate_from(tool_name, wrapped, caller).map_err(strip_queries_prefix)?;
    validated["queries"]
        .as_array_mut()
        .and_then(|arr| arr.first_mut())
        .map(serde_json::Value::take)
        .ok_or_else(|| ContractValidationError {
            issues: vec![ValidationIssue {
                rule_id: "validate.extract".to_owned(),
                path: Vec::new(),
                message: "validated queries array was empty".to_owned(),
                schema: None,
                received: None,
            }],
        })
}

fn strip_queries_prefix(mut error: ContractValidationError) -> ContractValidationError {
    for issue in &mut error.issues {
        if issue.path.first().map(String::as_str) == Some("queries")
            && issue.path.get(1).map(String::as_str) == Some("0")
        {
            issue.path.drain(..2);
        }
    }
    error
}
