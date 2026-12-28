//! One scenario table, run against every local walking tool: when a walk is
//! empty because its matches sit behind a skipped path, each tool names the
//! rule or directory, and its related request lifts exactly the
//! causes that held matches and runs to the match. When nothing sits behind
//! the skipped paths there is no lead.
use octocode_contract_types::LocalSearchQuery;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::test_support::{Fixture, simple_policy};
use octocode_test_support::json_fixture;
use octocode_tools_shared::empty_walk::Cause;
use octocode_tools_shared::structure_rows::CodeShape;
use octocode_tools_shared::structure_rows::ListingRow;
use serde_json::{Value, json};
use std::path::Path;

mod failures;
mod grouped;
mod scope;
mod skipped_leads;

const FLAGGED: [Cause; 3] = [Cause::Ignored, Cause::Hidden, Cause::DefaultExcluded];

/// A directory the walk skips, holding `needle.ts` (or, in the empty
/// scenario, a file nothing searches for).
struct Scenario {
    name: &'static str,
    gitignore: &'static str,
    /// Where `needle.ts` sits, root-relative.
    dir: &'static str,
    /// The causes that skip it.
    causes: &'static [Cause],
}

const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "gitignored",
        gitignore: "gen/\n",
        dir: "gen/inner",
        causes: &[Cause::Ignored],
    },
    Scenario {
        name: "hidden",
        gitignore: "",
        dir: ".cfg/inner",
        causes: &[Cause::Hidden],
    },
    Scenario {
        name: "default-excluded",
        gitignore: "",
        dir: "node_modules/pkg",
        causes: &[Cause::DefaultExcluded],
    },
    Scenario {
        name: "gitignored and hidden",
        gitignore: ".gen/\n",
        dir: ".gen",
        causes: &[Cause::Ignored, Cause::Hidden],
    },
    Scenario {
        name: "gitignored and default-excluded",
        gitignore: "build/\n",
        dir: "build/out",
        causes: &[Cause::Ignored, Cause::DefaultExcluded],
    },
];

/// One walking tool, driven through its own public entry.
struct Tool {
    name: &'static str,
    id: ToolId,
    /// Causes the tool's default walk skips by.
    skips: &'static [Cause],
    /// The query row over `root` that looks for `needle`.
    query: fn(&Path) -> Value,
    run: fn(&Path, &Value) -> Value,
    /// The run found the needle.
    found: fn(&Value) -> bool,
    /// How the tool's lead lifts `cause` for `scenario`, if it does.
    lifts: fn(ToolId, &Value, Cause, &Path, &Scenario) -> bool,
}

/// A lead that spells walk flags as fields lifts `cause` by setting its flag.
fn by_flag(tool: ToolId, lead: &Value, cause: Cause, _: &Path, _: &Scenario) -> bool {
    let (field, value) = cause.flag(tool);
    lead.get(field) == Some(&value)
}

fn row(root: &Path, fields: Value) -> Value {
    let mut row = json!({"path": root});
    row.as_object_mut()
        .expect("object")
        .extend(fields.as_object().expect("fields").clone());
    row
}

fn non_empty(out: &Value, field: &str) -> bool {
    out[field].as_array().is_some_and(|rows| !rows.is_empty())
}

fn local_search() -> Tool {
    use octocode_tool_local::local_search::execute_local_search;
    Tool {
        name: "localSearch",
        id: ToolId::LocalSearch,
        skips: &FLAGGED,
        query: |root| row(root, json_fixture(r#"{"matchString": ["needle"]}"#)),
        run: |root, query| {
            let (paths, security) = simple_policy(root);
            let query: LocalSearchQuery = serde_json::from_value(query.clone()).expect("query");
            let result = execute_local_search(
                octocode_runtime_base::test_support::BUILD_IDENTITY,
                &query,
                &paths,
                &security,
                &NeverCancel,
                None,
            )
            .expect("search");
            // The row as published: its partial reasons are written by `to_row`.
            result.to_row().expect("result")
        },
        found: |out| non_empty(out, "files"),
        lifts: by_flag,
    }
}

fn ast_match() -> Tool {
    Tool {
        name: "structureSearch match",
        id: ToolId::StructureSearch,
        skips: &FLAGGED,
        query: |root| {
            row(
                root,
                json_fixture(
                    r#"{
                        "operation": "match",
                        "parser": "typescript",
                        "rule": {"pattern": "function needle() {}"}
                    }"#,
                ),
            )
        },
        run: |root, query| run_ast(root, query),
        found: |out| out["matchCount"].as_u64().is_some_and(|count| count > 0),
        lifts: by_flag,
    }
}

fn run_ast(root: &Path, query: &Value) -> Value {
    use octocode_tool_ast::ast_search::execute_ast;
    let (paths, _) = simple_policy(root);
    let query: CodeShape = serde_json::from_value(query.clone()).expect("query");
    execute_ast(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &query,
        &paths,
        &NeverCancel,
        None,
    )
    .expect("structureSearch")
}

/// `symbols` honors `.gitignore` and hides dot entries like `match`;
/// `includeIgnored`, `includeHidden` and `defaultExcludes:false` lift them.
fn ast_symbols() -> Tool {
    Tool {
        name: "structureSearch symbols",
        id: ToolId::StructureSearch,
        skips: &[Cause::Ignored, Cause::Hidden, Cause::DefaultExcluded],
        query: |root| {
            row(
                root,
                json_fixture(
                    r#"{
                        "operation": "symbols",
                        "symbolFilter": {"terms": ["needle"], "mode": "exact"}
                    }"#,
                ),
            )
        },
        run: |root, query| run_ast(root, query),
        found: |out| non_empty(out, "files"),
        lifts: by_flag,
    }
}

/// Whether a run is a structureSearch code-shape row (match, symbols),
/// not one of its listings.
fn code_shape(name: &str) -> bool {
    matches!(name, "structureSearch match" | "structureSearch symbols")
}

fn structure(operation: &'static str, skips: &'static [Cause]) -> Tool {
    Tool {
        name: if operation == "tree" {
            "structureSearch tree"
        } else {
            "structureSearch files"
        },
        id: ToolId::StructureSearch,
        skips,
        query: if operation == "tree" {
            |root| {
                row(
                    root,
                    json_fixture(r#"{"operation": "tree", "maxDepth": 10, "extensions": ["ts"]}"#),
                )
            }
        } else {
            |root| {
                row(
                    root,
                    json_fixture(r#"{"operation": "files", "extensions": ["ts"]}"#),
                )
            }
        },
        run: |root, query| {
            use octocode_tool_local::structure_search::execute_structure;
            let (paths, security) = simple_policy(root);
            let query: ListingRow = serde_json::from_value(query.clone()).expect("query");
            execute_structure(&query, &paths, &security, &NeverCancel, None).expect("structure")
        },
        found: |out| non_empty(out, "files"),
        lifts: by_flag,
    }
}

fn tools() -> Vec<Tool> {
    vec![
        local_search(),
        ast_match(),
        ast_symbols(),
        structure("tree", &FLAGGED),
        structure("files", &FLAGGED),
    ]
}

/// What a result says in prose (leads excluded): every hint, in order, and
/// every warning and notice.
fn prose(out: &Value) -> String {
    let mut text = Vec::new();
    let hints = match &out["hints"] {
        Value::Object(map) => map.get("text"),
        hints => Some(hints),
    };
    if let Some(Value::Array(items)) = hints {
        text.extend(items.iter().filter_map(Value::as_str));
    }
    for channel in ["warnings", "notices"] {
        if let Value::Array(items) = &out[channel] {
            text.extend(items.iter().filter_map(Value::as_str));
        }
    }
    text.join(" | ")
}

fn skipped_query(out: &Value) -> Option<Value> {
    let call = out["related"].as_array()?.iter().find(|call| {
        let row = &call["input"]["queries"][0];
        let Some(tool) = call["tool"].as_str().and_then(ToolId::from_name) else {
            return false;
        };
        call["kind"] == "related"
            && FLAGGED.iter().any(|cause| {
                let (field, value) = cause.flag(tool);
                row.get(field) == Some(&value)
            })
    })?;
    octocode_runtime_base::contracts::validate(
        call["tool"].as_str().expect("tool"),
        call["input"].clone(),
    )
    .unwrap_or_else(|error| panic!("Invalid public related call {call}: {:?}", error.issues));
    Some(call["input"]["queries"][0].clone())
}

/// `root` with a visible markdown file and the scenario's skipped directory
/// holding `file`; a git marker and `.gitignore` when the scenario has
/// ignore rules. Without rules it lies outside any git work tree, where a
/// default-excluded name is pruned by its name alone (inside one, only
/// where git ignores it).
fn repo(scenario: &Scenario, file: &str, text: &str) -> Fixture {
    let root = Fixture::new();
    if !scenario.gitignore.is_empty() {
        std::fs::create_dir(root.0.join(".git")).expect("repository marker");
        std::fs::write(root.0.join(".gitignore"), scenario.gitignore).expect("gitignore");
    }
    std::fs::write(root.0.join("visible.md"), "nothing here\n").expect("visible");
    std::fs::create_dir_all(root.0.join(scenario.dir)).expect("skipped dir");
    std::fs::write(root.0.join(scenario.dir).join(file), text).expect("skipped file");
    root
}

fn describe(tool: &Tool, scenario: &Scenario) -> String {
    format!("{} / {}", tool.name, scenario.name)
}
