//! A structureSearch row's `content` is inline source, not the caller's own words:
//! bounded by the contract's limit of the field, never by a query string's,
//! and redacted in place where a caller's word would be refused.
use super::*;
use crate::id::ToolId;
use serde_json::json;

/// A fake GitHub token: `ghp_` and 36 alphanumerics.
const TOKEN: &str = "ghp_a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8";

fn policy() -> InputPolicy {
    InputPolicy::of(ToolId::StructureSearch)
}

fn limit() -> usize {
    match policy() {
        InputPolicy::LocalSnippet { content_limit } => content_limit,
        other => panic!("structureSearch rows take inline content: {other:?}"),
    }
}

fn row(code: &str) -> Value {
    json!({"operation":"syntaxTree","content":code,"parser":"typescript"})
}

/// Only the tool whose contract bounds its inline `content` takes it as source.
#[test]
fn only_ast_search_rows_hold_inline_source() {
    for tool in ToolId::ALL {
        let snippet = matches!(InputPolicy::of(tool), InputPolicy::LocalSnippet { .. });
        assert_eq!(snippet, tool == ToolId::StructureSearch, "{tool:?}");
    }
    // Source a read returned in one default page can be sent back whole.
    assert!(
        limit() >= crate::id::DEFAULT_RESPONSE_CHARS,
        "a snippet holds one default page of source"
    );
}

#[test]
fn a_credential_in_code_is_redacted_in_place_and_is_no_admitted_text() {
    let security = ContentSecurity::new();
    let code = format!("const key = \"{TOKEN}\";\nuse(key);\n");
    let checked = security
        .check_input(row(&code), policy())
        .expect("a snippet holding a credential runs");
    let shown = checked["content"].as_str().expect("content");
    assert!(!shown.contains(TOKEN), "{shown}");
    assert!(shown.starts_with("const key = \""), "{shown}");
    assert!(shown.ends_with("\";\nuse(key);\n"), "{shown}");
    // Nothing of the snippet is the caller's own text an output may restore.
    let own = Admitted::of([&checked]);
    assert!(!own.occurs_in(shown), "{own:?}");
    assert!(own.occurs_in("typescript"));
    // The gate is the same on the shown text: a saved row opens unchanged.
    let again = security
        .check_saved_input(
            checked.clone().into_value(),
            policy(),
            ToolId::StructureSearch,
        )
        .expect("a saved snippet row");
    assert_eq!(again["content"], checked["content"]);
}

#[test]
fn a_credential_beside_code_is_still_refused() {
    let security = ContentSecurity::new();
    let mut with_rule = row("foo(1)");
    with_rule["rule"] = json!({"pattern": TOKEN});
    let issues = security
        .check_input(with_rule, policy())
        .expect_err("a rule's own text is the caller's");
    assert!(
        issues
            .iter()
            .any(|issue| issue.rule_id == "security.credential"),
        "{issues:?}"
    );
    // Only the row's own `content`: one nested in another field is a word.
    let nested = json!({"operation":"match","path":"src","rule":{"content": TOKEN}});
    assert!(security.check_input(nested, policy()).is_err());
    // A path of this machine may still spell one.
    let path = json!({"operation":"syntaxTree","path": format!("deploy-{TOKEN}.ts")});
    assert!(security.check_input(path, policy()).is_ok());
}

#[test]
fn code_is_bounded_by_its_own_limit_in_characters() {
    let security = ContentSecurity::new();
    // Escapes and astral characters count once each, as the contract counts.
    let line = "f(\"\u{1F600}\");\n";
    let unit = line.chars().count();
    let within = line.repeat(limit() / unit);
    // Within the limit in characters, past it in bytes and escaped units.
    assert!(within.len() > limit() && within.chars().count() <= limit());
    assert!(security.check_input(row(&within), policy()).is_ok());
    // Between the snippet's bound and a query string's, the snippet's own
    // decides: a longer one runs past a query string's bound, a shorter one
    // refuses within it.
    let between = "a".repeat(limit().min(MAX_STRING_LENGTH) + 1);
    assert_eq!(
        security.check_input(row(&between), policy()).is_ok(),
        limit() > MAX_STRING_LENGTH,
        "{} characters",
        between.len()
    );
    let over = "a".repeat(limit() + 1);
    let issues = security
        .check_input(row(&over), policy())
        .expect_err("past the limit");
    assert!(
        issues
            .iter()
            .any(|issue| issue.message.contains(&limit().to_string())
                && issue.message.contains("content")),
        "{issues:?}"
    );
    // Every other string keeps a query string's bound.
    let mut long_goal = row("foo(1)");
    long_goal["mainGoal"] = json!("a".repeat(MAX_STRING_LENGTH + 1));
    assert!(security.check_input(long_goal, policy()).is_err());
}

#[test]
fn clasify_nested_evidence_objects_admit_large_arrays_and_reserved_keys_while_redacting_secrets() {
    let security = ContentSecurity::new();
    let clasify_policy = InputPolicy::of(ToolId::Clasify);
    let rows: Vec<Value> = (0..105).map(|i| json!(format!("item-{i}"))).collect();
    let query = json!({
        "operation": "evaluate",
        "mainGoal": "triage",
        "content": {
            "constructor": "fn",
            "__proto__": "ok",
            "": 1,
            "rows": rows,
            "nested": [{"prototype": format!("key={TOKEN}"), "items": (0..105).collect::<Vec<_>>()}],
        },
        "questions": {
            "q": {"type": "noul", "instructions": "is ok"}
        }
    });
    let checked = security
        .check_input(query, clasify_policy)
        .expect("nested clasify.content objects and >100-item arrays run");
    assert_eq!(checked["content"]["constructor"], "fn");
    assert_eq!(
        checked["content"]["rows"].as_array().map(Vec::len),
        Some(105)
    );
    let nested_val = checked["content"]["nested"][0]["prototype"]
        .as_str()
        .expect("nested string");
    assert!(!nested_val.contains(TOKEN), "{nested_val}");

    let mut provider_row = serde_json::Map::new();
    provider_row.insert("background".into(), json!(format!("context {TOKEN}")));
    provider_row.insert("content".into(), json!("ok"));
    assert!(security.hide_provider_text(&mut provider_row, "content"));
    assert!(
        !provider_row["background"]
            .as_str()
            .expect("background")
            .contains(TOKEN)
    );

    // Outside `content`, `"constructor"` and >100-item arrays remain blocked.
    let bad_questions = json!({
        "operation": "evaluate",
        "mainGoal": "check",
        "content": "hello",
        "questions": {
            "constructor": {"type": "noul", "instructions": "bad"}
        }
    });
    assert!(security.check_input(bad_questions, clasify_policy).is_err());
}
