use super::*;
use octocode_test_support::json_fixture;

/// A bounded value (the clasify answer `type` enum) is never free text;
/// file content is; a path the schema does not reach stays whole.
#[test]
fn free_text_follows_the_output_schema() {
    assert!(!free_text_at(ToolId::Clasify, "/data/answers/q0/type"));
    assert!(!free_text_at(ToolId::Clasify, "/data/questions/q0/type"));
    assert!(free_text_at(ToolId::GhGetFileContent, "/data/content"));
    assert!(!free_text_at(ToolId::GhGetFileContent, "/data/undeclared"));
}

/// Required evidence is emptied only where the output schema admits the
/// empty form: a score question's levels (at least two items) and a
/// choice question's labels (at least one property) repeat whole.
/// `instructions` is optional beside a `noul` question's `criteria`
/// (`clasify.noul-needs-one`), so the schema declares no repeat of it: a
/// later part leaves it out.
#[test]
fn emptying_honours_the_output_schema_bounds() {
    use serde_json::json;
    let clasify = page_context_fields(ToolId::Clasify);
    let later = |pointer: &str, value: serde_json::Value| {
        let mut kept = value;
        assert!(clasify.keep_later(pointer, &mut kept), "{pointer}");
        kept
    };
    for (pointer, value) in [
        (
            "/data/questions/q/criteria",
            json_fixture(r#"["low", "high"]"#),
        ),
        (
            "/data/questions/q/criteria",
            json_fixture(r#"{"yes": "holds"}"#),
        ),
    ] {
        assert_eq!(later(pointer, value.clone()), value, "{pointer}");
    }
    let mut instructions = json!("one named fact");
    assert!(
        !clasify.keep_later("/data/questions/q/instructions", &mut instructions),
        "an optional field the schema does not declare is not repeated"
    );
    // A section's byte pair and context are details fields, optional in
    // the schema: a later part leaves them out, they are stated once.
    for pointer in [
        "/data/resources/r/sections/0/target/bytes",
        "/data/resources/r/sections/0/context",
    ] {
        let mut kept = json_fixture(r#"[0, 40]"#);
        assert!(!clasify.keep_later(pointer, &mut kept), "{pointer}");
    }
}

/// A later part keeps every required member, so it validates against the
/// published output schema: for every tool and every required-evidence
/// pointer, a string the schema leaves unbounded is kept as `""`, and one
/// it bounds rides whole and unchanged.
#[test]
fn a_later_part_keeps_required_free_text_empty_for_every_tool() {
    let mut emptied = 0;
    for tool in ToolId::ALL {
        let contract = crate::contracts::tool_contract(tool).expect("embedded contract");
        let fields = page_context_fields(tool);
        for pointer in contract["pageContextFields"]["requiredEvidence"]
            .as_array()
            .expect("required evidence list")
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(|pointer| pointer.replace('*', "0"))
        {
            let text = serde_json::json!("evidence text");
            let mut later = text.clone();
            let kept = fields.keep_later(&pointer, &mut later);
            assert!(kept, "{tool:?} {pointer}: a required member stays");
            if emptiable_at(tool, &pointer, &text) {
                emptied += 1;
                assert_eq!(later, "", "{tool:?} {pointer}: free text empties");
            } else {
                assert!(kept, "{tool:?} {pointer}");
                assert_eq!(later, text, "{tool:?} {pointer}: whole when bounded");
            }
        }
    }
    assert!(emptied > 0, "some required free text is declared");
}

#[test]
fn every_tool_declares_each_page_context_pointer_once() {
    for tool in ToolId::ALL {
        let contract = crate::contracts::tool_contract(tool).expect("embedded contract");
        let declared = ["required", "requiredEvidence", "optional"]
            .iter()
            .flat_map(|kind| {
                contract["pageContextFields"][*kind]
                    .as_array()
                    .expect("page context list")
                    .iter()
                    .filter_map(serde_json::Value::as_str)
            })
            .collect::<Vec<_>>();
        let unique = declared.iter().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(unique.len(), declared.len(), "{tool:?}");
        assert_eq!(
            page_context_fields(tool).kinds.len(),
            declared.len(),
            "{tool:?}"
        );
    }
}

/// Page context names a member of one object, not every member of that
/// name: a related call's required `content` input leaves the row's
/// optional `path` first-part evidence, and a recursive member resolves
/// through its collection reference.
#[test]
fn page_context_resolves_by_row_pointer() {
    let fetch = page_context_fields(ToolId::LocalFetch);
    assert_eq!(
        fetch.at("/data/content"),
        Some(PageContext::RequiredEvidence)
    );
    assert_eq!(fetch.at("/data/path"), Some(PageContext::Optional));
    assert_eq!(fetch.at("/data/related/0/input/queries/0/content"), None);
    assert_eq!(fetch.at("/data/pagination"), Some(PageContext::Optional));
    let outline = page_context_fields(ToolId::StructureSearch);
    assert_eq!(
        outline.at("/data/symbols/3/members/0/members/1/exported"),
        outline.at("/data/symbols/0/exported"),
    );
    assert_eq!(
        outline.at("/data/symbols/0/exported"),
        Some(PageContext::Optional)
    );
}

#[test]
fn optional_collection_slots_sit_at_fixed_places() {
    for tool in ToolId::ALL {
        let context = page_context_fields(tool);
        assert!(
            context
                .optional_paths
                .iter()
                .all(|path| !path.contains("/*")),
            "{tool:?}"
        );
    }
    for tool in [
        ToolId::LocalSearch,
        ToolId::StructureSearch,
        ToolId::StructureSearch,
    ] {
        let context = page_context_fields(tool);
        assert!(context.optional_paths.contains("/data/skippedPaths"));
        assert!(
            !context
                .optional_paths
                .contains("/data/skippedPaths/entries")
        );
        assert!(!context.optional_paths.contains("/data/files"));
    }
}

/// The field that says how a row reads (`/data/operation`: match, symbols,
/// sections, …) names the row: a later part of a split row keeps it whole
/// on every tool whose output schema states it, so a part read alone (a
/// cursor page) prints and reads as its operation.
#[test]
fn a_later_part_keeps_the_row_s_operation_whole_on_every_tool() {
    use crate::contracts::schema_facts::{item_schemas, property_schemas};
    // The tools whose row `data` declares `operation` (an open record that
    // only admits it does not state it).
    let declares = |tool: ToolId| {
        let contract = crate::contracts::tool_contract(tool).expect("embedded contract");
        let schema = &contract["outputSchema"];
        let defs = &schema["$defs"];
        property_schemas(schema, defs, "results")
            .into_iter()
            .flat_map(|results| item_schemas(results, defs))
            .flat_map(|row| property_schemas(row, defs, "data"))
            .any(|data| !property_schemas(data, defs, "operation").is_empty())
    };
    let mut stated = Vec::new();
    for tool in ToolId::ALL {
        if !declares(tool) {
            continue;
        }
        stated.push(tool);
        let named = serde_json::json!("match");
        let mut later = named.clone();
        let kept = page_context_fields(tool).keep_later("/data/operation", &mut later);
        assert!(
            kept && later == named,
            "{tool:?}: a later part drops or empties the row's operation ({later})"
        );
    }
    assert!(stated.contains(&ToolId::StructureSearch), "{stated:?}");
    assert!(!stated.contains(&ToolId::GhSearchCode), "{stated:?}");
}

/// The field that names a GitHub row's file (`ghGetFileContent` `path`) or
/// the branch or tag it read (`ghStructure`, `ghCloneRepo` `ref`) names the
/// row, not the page: a later part of a split row keeps it whole, as a
/// cursor page restates it, so a part read alone is citable on its own.
#[test]
fn a_later_part_keeps_the_github_row_s_path_and_ref_whole() {
    for (tool, pointer, value) in [
        (ToolId::GhGetFileContent, "/data/path", "src/flask/app.py"),
        (ToolId::GhStructure, "/data/ref", "main"),
        (ToolId::GhCloneRepo, "/data/ref", "main"),
    ] {
        let named = serde_json::json!(value);
        let mut later = named.clone();
        let kept = page_context_fields(tool).keep_later(pointer, &mut later);
        assert!(
            kept && later == named,
            "{tool:?}: a later part drops or empties {pointer} ({later})"
        );
    }
}

/// The required strings that say something about the row or element holding
/// them, by name: delivered once, so a later part states them empty. Every
/// other required string names its holder.
const DESCRIBES: &[&str] = &[
    "answer",
    "author",
    "category",
    "choice",
    "content",
    "contents",
    "createdAt",
    "defaultBranch",
    "description",
    "error",
    "kind",
    "message",
    "node",
    "note",
    "range",
    "reason",
    "releaseDate",
    "state",
    "title",
    "type",
    "value",
    "vector",
    "via",
    "why",
];

/// Whether a schema of `tool`'s output at row pointer `pointer` is a string.
fn holds_text(tool: ToolId, pointer: &str) -> bool {
    fn text(schema: &serde_json::Value, defs: &serde_json::Value, depth: usize) -> bool {
        let schema = crate::contracts::resolve_ref(schema, defs);
        schema["type"] == "string"
            || (depth < 16
                && ["anyOf", "oneOf", "allOf"].iter().any(|key| {
                    schema[*key]
                        .as_array()
                        .is_some_and(|forms| forms.iter().any(|form| text(form, defs, depth + 1)))
                }))
    }
    schemas_at(tool, pointer)
        .is_some_and(|(at, defs)| at.iter().any(|schema| text(schema, defs, 0)))
}

/// A name (a checkout's `path`, a repository's `repo`, a credited `login`)
/// says what a part of a split row belongs to, so no tool's later part
/// blanks one: a required string is either an identity core declares, whole
/// on every part, or one of [`DESCRIBES`].
#[test]
fn a_later_part_blanks_no_name_on_any_tool() {
    let (mut blanked, mut described) = (Vec::new(), std::collections::BTreeSet::new());
    for tool in ToolId::ALL {
        let contract = crate::contracts::tool_contract(tool).expect("embedded contract");
        let fields = page_context_fields(tool);
        for declared in contract["pageContextFields"]["requiredEvidence"]
            .as_array()
            .expect("required evidence list")
            .iter()
            .filter_map(serde_json::Value::as_str)
        {
            let pointer = declared.replace('*', "0");
            let mut later = serde_json::json!("a name");
            if !holds_text(tool, &pointer)
                || fields.repeats_whole(&pointer)
                || !fields.keep_later(&pointer, &mut later)
                || later != ""
            {
                continue;
            }
            let name = declared.rsplit('/').next().unwrap_or_default();
            if DESCRIBES.contains(&name) {
                described.insert(name);
            } else {
                blanked.push(format!("{tool:?} {declared}"));
            }
        }
    }
    assert!(
        blanked.is_empty(),
        "a later part blanks these names; declare them identity in core, or list a description: {blanked:#?}"
    );
    let unused: Vec<_> = DESCRIBES
        .iter()
        .filter(|name| !described.contains(*name))
        .collect();
    assert!(
        unused.is_empty(),
        "no tool states these (delete): {unused:?}"
    );
}
