//! The text form at the boundary: decoded on the way in, written on the way
//! out, and the decoded query is the one the engine's contract checks.
use super::{Caller, Read, field, read_row, write_calls};
use crate::contracts::{prepare_rows, rg_command, validate, validate_query};
use crate::id::ToolId;
use serde_json::{Value, json};

fn row_path() -> Vec<String> {
    vec!["queries".into(), "0".into()]
}

#[test]
fn the_contract_names_the_text_field_native_reads() {
    assert_eq!(field(ToolId::LocalSearch), Some(rg_command::FIELD));
    for tool in ToolId::ALL {
        if let Some(text) = field(tool) {
            assert_eq!(
                text,
                rg_command::FIELD,
                "{} declares a text field with no reader",
                tool.as_str()
            );
        }
    }
}

#[test]
fn an_agent_row_is_its_text_and_reads_as_the_checked_query() {
    let rows = prepare_rows(
        "localSearch",
        json!({"queries": [{"rgCommand": "rg -w -t rust NewRegistry src"}]}),
    )
    .expect("valid");
    let row = rows[0].as_ref().expect("row admitted");
    assert_eq!(row["matchString"], json!(["NewRegistry"]));
    assert_eq!(row["path"], "src");
    assert_eq!(row["wholeWord"], true);
    assert_eq!(row["fileType"], "rust");
}

#[test]
fn an_agent_structured_row_is_refused_with_the_text_that_states_it() {
    let error = prepare_rows(
        "localSearch",
        json!({"queries": [{"path": "src", "matchString": ["x"]}]}),
    )
    .expect_err("structured rows are not the agent form");
    let message = &error.issues[0].message;
    assert!(message.contains("rgCommand"), "{message}");
    assert!(
        message.contains(r#"{"rgCommand":"rg -i x src"}"#),
        "{message}"
    );
}

#[test]
fn a_bad_command_refuses_its_own_row_only() {
    let rows = prepare_rows(
        "localSearch",
        json!({"queries": [
            {"rgCommand": "rg x src | head"},
            {"rgCommand": "rg y src"}
        ]}),
    )
    .expect("one valid row runs");
    let refused = rows[0].as_ref().expect_err("the pipe is refused");
    assert_eq!(refused.issues[0].path, ["queries", "0", "rgCommand"]);
    assert!(refused.issues[0].message.contains("no shell"));
    assert!(rows[1].is_ok());
}

#[test]
fn the_text_is_the_whole_row_except_restored_progress() {
    let mut extra = json!({"rgCommand": "rg x", "path": "src"});
    let refused = read_row(ToolId::LocalSearch, &mut extra, Caller::Agent, &row_path())
        .expect_err("a field beside the text");
    assert_eq!(refused.path, ["queries", "0", "path"]);
    let progress = crate::contracts::state_fields(ToolId::LocalSearch)
        .iter()
        .next()
        .expect("localSearch pages by private progress")
        .clone();
    let mut saved = json!({"rgCommand": "rg x", progress.clone(): 1});
    assert_eq!(
        read_row(ToolId::LocalSearch, &mut saved, Caller::Saved, &row_path()),
        Ok(Read::Decoded(rg_command::FIELD))
    );
    assert_eq!(saved[&progress], 1);
}

#[test]
fn internal_rows_may_stay_structured() {
    validate(
        "localSearch",
        json!({"queries": [{"path": ".", "matchString": ["x"]}]}),
    )
    .expect("native builds structured rows");
    validate_query("localSearch", json!({"rgCommand": "rg x"})).expect("and reads text ones");
}

#[test]
fn a_checked_field_names_the_text_it_was_read_from() {
    let error = prepare_rows(
        "localSearch",
        json!({"queries": [{"rgCommand": "rg -A 100000 x src"}]}),
    )
    .and_then(|rows| rows.into_iter().next().expect("one row"))
    .expect_err("more context than a row takes");
    let issue = &error.issues[0];
    assert_eq!(issue.path, ["queries", "0", "rgCommand"]);
    assert!(issue.schema.is_none());
}

#[test]
fn a_published_call_writes_rows_and_nested_sources_as_text() {
    let structured = json!({"path": "src", "matchString": ["retry"], "regexEngine": "literal", "caseMode": "sensitive"});
    let mut related = json!({"queries": [structured.clone()]});
    write_calls(ToolId::LocalSearch, &mut related, true).expect("encodable");
    assert_eq!(related, json!({"queries": [{"rgCommand": "rg retry src"}]}));
    let mut clasify = json!({"queries": [{
        "operation": "evaluate",
        "source": {"tool": "localSearch", "query": structured},
        "questions": {"q": {"type": "noul", "instructions": "It retries."}}
    }]});
    write_calls(ToolId::Clasify, &mut clasify, false).expect("encodable");
    assert_eq!(
        clasify["queries"][0]["source"]["query"],
        json!({"rgCommand": "rg retry src"})
    );
    validate("clasify", clasify).expect("the written source is admitted");
}

#[test]
fn a_nested_source_is_the_text_a_direct_call_takes() {
    let error = validate(
        "clasify",
        json!({"queries": [{
            "operation": "evaluate",
            "source": {"tool": "localSearch", "query": {"path": "src", "matchString": ["x"]}},
            "questions": {"q": {"type": "noul", "instructions": "It retries."}}
        }]}),
    )
    .expect_err("a structured source is not what a caller writes");
    assert!(
        error
            .issues
            .iter()
            .any(|issue| issue.message.contains("rgCommand")),
        "{error:?}"
    );
}

/// Every localSearch row core accepts, with native's defaults stated, has a
/// command, and that command is what the query it reads as writes again:
/// what native emits can always be written as text, and writing is stable.
/// (That the command searches the same as the row is `rg_command`'s test.)
#[test]
fn every_accepted_fixture_row_writes_as_a_command_that_reads_back_the_same() {
    let fixtures: Vec<Value> =
        serde_json::from_str(crate::contracts::generated::CONTRACT_FIXTURES_JSON)
            .expect("fixtures");
    let mut checked = 0;
    for fixture in fixtures
        .iter()
        .filter(|fixture| fixture["tool"] == "localSearch" && fixture["accepted"] == true)
    {
        for row in fixture["input"]["queries"].as_array().into_iter().flatten() {
            let normalized = validate_query("localSearch", row.clone()).expect("accepted");
            let mut written = json!({"queries": [normalized.clone()]});
            write_calls(ToolId::LocalSearch, &mut written, true)
                .unwrap_or_else(|error| panic!("{}: {error}", fixture["id"]));
            let read = validate_query("localSearch", written["queries"][0].clone())
                .unwrap_or_else(|error| panic!("{}: {error:?}", fixture["id"]));
            let mut again = json!({"queries": [read]});
            write_calls(ToolId::LocalSearch, &mut again, true).expect("written once");
            assert_eq!(again, written, "{}", fixture["id"]);
            checked += 1;
        }
    }
    assert!(checked > 0);
}

/// A finished call is described as it ran: its command read as the query
/// it states, the row's other fields kept, and a command that does not
/// read left as sent.
#[test]
fn a_call_as_run_reads_its_command_as_the_query_it_states() {
    let ran = crate::contracts::input_as_run(
        "localSearch",
        json!({"queries": [{"rgCommand": "rg -C 2 needle src"}, {"rgCommand": "rg x | wc"}]}),
    );
    assert_eq!(ran["queries"][0]["matchString"], json!(["needle"]), "{ran}");
    assert_eq!(ran["queries"][0]["path"], "src", "{ran}");
    assert_eq!(
        ran["queries"][0]["contextLines"],
        json!({"before": 2, "after": 2}),
        "{ran}"
    );
    assert_eq!(
        ran["queries"][1],
        json!({"rgCommand": "rg x | wc"}),
        "{ran}"
    );
}

/// A field core declares beside the text (`minify`, which rg has no flag
/// for) is the agent's to write next to the command: admitted and kept on
/// the decoded query, and kept beside the text of every call native writes
/// or suggests.
#[test]
fn a_field_beside_the_text_passes_through_both_ways() {
    let rows = prepare_rows(
        "localSearch",
        json!({"queries": [{"rgCommand": "rg -w NewRegistry src", "minify": true}]}),
    )
    .expect("minify is written beside the command");
    let row = rows[0].as_ref().expect("row admitted");
    assert_eq!(row["minify"], true);
    assert_eq!(row["matchString"], json!(["NewRegistry"]));
    let mut related = json!({"queries": [{
        "path": "src", "matchString": ["retry"], "regexEngine": "literal",
        "caseMode": "sensitive", "minify": true
    }]});
    write_calls(ToolId::LocalSearch, &mut related, true).expect("encodable");
    assert_eq!(
        related,
        json!({"queries": [{"rgCommand": "rg retry src", "minify": true}]})
    );
    validate("localSearch", related).expect("the written call is admitted");
    let error = prepare_rows(
        "localSearch",
        json!({"queries": [{"path": "src", "matchString": ["x"], "minify": true}]}),
    )
    .expect_err("structured rows are not the agent form");
    assert!(
        error.issues[0]
            .message
            .contains(r#"{"minify":true,"rgCommand":"rg -i x src"}"#)
            || error.issues[0]
                .message
                .contains(r#"{"rgCommand":"rg -i x src","minify":true}"#),
        "{}",
        error.issues[0].message
    );
}
