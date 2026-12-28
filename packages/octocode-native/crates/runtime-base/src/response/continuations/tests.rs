use super::*;
use crate::response::result::Continuation;
use octocode_test_support::json_fixture;
use serde_json::json;

fn scope() -> Scope<'static> {
    Scope {
        is_available: &|_| true,
        materializes: true,
    }
}

#[test]
fn continuation_retains_complete_normalized_request_and_publishes_only_issued_handle() {
    let request = json_fixture(
        r#"{
            "queries": [{"operation": "tree", "path": "src", "rowOffset": 2}],
            "responseChars": 2000
        }"#,
    );
    let mut output = json!({"results":[{"index":7,"data":{"next":{"nextPage":Continuation::continued_input(ToolId::StructureSearch,request.clone()).build()}}}]});
    let mut saved = Vec::new();
    finalize(
        &mut output,
        ToolId::StructureSearch,
        &scope(),
        &mut |tool, input, origin| {
            saved.push((tool, input, origin));
            Some("issued-handle".into())
        },
    )
    .expect("valid continuation");
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].2, Some(7));
    assert_eq!(saved[0].0, ToolId::StructureSearch);
    assert_eq!(saved[0].1["queries"][0]["path"], "src");
    assert_eq!(saved[0].1["queries"][0]["rowOffset"], 2);
    assert_eq!(saved[0].1["responseChars"], 2000);
    assert_eq!(
        output["results"][0]["data"]["next"]["nextPage"]["input"],
        json_fixture(r#"{"cursor": "issued-handle"}"#)
    );
}

#[test]
fn related_requests_remain_complete_and_never_create_cursor_work() {
    let input = json_fixture(r#"{"queries": [{"path": "src/a.rs"}]}"#);
    let related = Continuation::related_input(ToolId::LocalFetch, input.clone()).build();
    let mut output = json!({"results":[{"index":0,"data":{"related":[related]}}]});
    finalize(
        &mut output,
        ToolId::StructureSearch,
        &scope(),
        &mut |_, _, _| panic!("related request must not be saved"),
    )
    .expect("related");
    assert_eq!(output["results"][0]["data"]["related"][0]["input"], input);
}

#[test]
fn provider_data_that_resembles_a_call_is_never_rewritten() {
    let lookalike = json_fixture(
        r#"{
            "kind": "continue",
            "tool": "localFetch",
            "input": {"queries": [{"path": "secret-looking-provider-value"}]}
        }"#,
    );
    let mut output = json!({"results":[{"index":0,"data":{"metadata":lookalike.clone()}}]});
    finalize(
        &mut output,
        ToolId::ArtifactSearch,
        &scope(),
        &mut |_, _, _| panic!("provider evidence is not a continuation"),
    )
    .expect("no declared calls");
    assert_eq!(output["results"][0]["data"]["metadata"], lookalike);
}

#[test]
fn storage_failure_and_invalid_private_state_never_publish_a_handle() {
    for request in [
        json_fixture(
            r#"{
                "queries": [{"operation": "tree", "path": "src", "rowOffset": 2}]
            }"#,
        ),
        json_fixture(
            r#"{
                "queries": [{"operation": "tree", "path": "src", "rowOffset": -1}]
            }"#,
        ),
    ] {
        // Raw, as publication receives it: the builder already rejects the
        // invalid one where it is built, and publication stays the gate.
        let call =
            json!({"kind":"continue","tool":ToolId::StructureSearch.as_str(),"input":request});
        let mut output = json!({"results":[{"index":0,"data":{"next":{"nextPage":call}}}]});
        assert!(
            finalize(
                &mut output,
                ToolId::StructureSearch,
                &scope(),
                &mut |_, _, _| None
            )
            .is_err()
        );
        assert!(
            output["results"][0]["data"]["next"]["nextPage"]["input"]
                .get("cursor")
                .is_none()
        );
    }
}

#[test]
fn unavailable_required_work_fails_and_optional_related_work_is_removed() {
    let unavailable = Scope {
        is_available: &|_| false,
        ..scope()
    };
    let mut output = json!({"results":[{"index":0,"data":{"related":[Continuation::related(ToolId::LocalFetch,json_fixture(r#"{"path": "a"}"#)).build()]}}]});
    finalize(
        &mut output,
        ToolId::StructureSearch,
        &unavailable,
        &mut |_, _, _| None,
    )
    .expect("optional unavailable lead");
    assert_eq!(output["results"][0]["data"]["related"], json!([]));
    output["results"][0]["data"]["next"] = json!({"nextPage":Continuation::continued(ToolId::StructureSearch,json_fixture(r#"{"operation": "tree", "path": "src", "rowOffset": 2}"#)).build()});
    assert!(
        finalize(
            &mut output,
            ToolId::StructureSearch,
            &unavailable,
            &mut |_, _, _| None
        )
        .is_err()
    );
}

/// Of a row's ways to do one job, a reply offers the first its host can run
/// and follow up, with that way's hint on the row, never the private mark.
#[test]
fn a_row_offers_the_first_way_its_host_can_run_with_its_hint() {
    let listing = |extra: Value| {
        let mut row = json!({"operation": "tree", "owner": "o", "repo": "r", "path": "src"});
        if let (Some(row), Value::Object(extra)) = (row.as_object_mut(), extra) {
            row.extend(extra);
        }
        Continuation::related(ToolId::GhStructure, row).build()
    };
    let clone = Continuation::related(ToolId::GhCloneRepo, json!({"owner": "o", "repo": "r"}));
    let row = json!({"hints": ["kept"], "related": [
        one_of(clone.build(), ToolId::LocalSearch, "cloned"),
        one_of(listing(json!({"materialize": true})), ToolId::LocalSearch, "written"),
        one_of(listing(json!({})), ToolId::GhGetFileContent, "listed"),
        listing(json!({"maxDepth": 2})),
    ]});
    for (missing, materializes, hint) in [
        (&[][..], true, Some("cloned")),
        (&["ghCloneRepo"], true, Some("written")),
        (&["ghCloneRepo"], false, Some("listed")),
        (&["localSearch"], true, Some("listed")),
        (&["localSearch", "ghGetFileContent"], true, None),
    ] {
        let mut output = json!({"results":[{"index":0,"data":row},{"index":1,"data":row}]});
        finalize(
            &mut output,
            ToolId::GhSearchCode,
            &Scope {
                is_available: &|tool| !missing.contains(&tool),
                materializes,
            },
            &mut |_, _, _| panic!("related requests save nothing"),
        )
        .expect("published");
        for shown in output["results"].as_array().expect("rows") {
            let data = &shown["data"];
            let mut hints = vec!["kept"];
            hints.extend(hint);
            assert_eq!(data["hints"], json!(hints), "{missing:?}: {data}");
            let related = data["related"].as_array().expect("related");
            assert_eq!(related.len(), hints.len(), "{missing:?}: {data}");
            let last = &related[related.len() - 1]["input"]["queries"][0];
            assert_eq!(last["maxDepth"], 2, "an unmarked call stays: {data}");
        }
        assert!(!output.to_string().contains(ONE_OF_KEY), "{output}");
    }
}

#[test]
fn named_evidence_channels_and_classification_resources_publish_issued_handles() {
    let read = || {
        Continuation::continued(
            ToolId::LocalFetch,
            json_fixture(
                r#"{
                    "path": "src/a.rs",
                    "readProgress": {"unit": "lines", "offset": 8}
                }"#,
            ),
        )
        .build()
    };
    for (tool, mut output, pointer) in [
        (
            ToolId::LocalSearch,
            json!({"results":[{"index":0,"data":{"next":{"read":read()}}}]}),
            "/results/0/data/next/read/input",
        ),
        (
            ToolId::Clasify,
            json!({"results":[{"index":0,"data":{"resources":{"file":{"read":read()}}}}]}),
            "/results/0/data/resources/file/read/input",
        ),
    ] {
        let mut saved = Vec::new();
        finalize(&mut output, tool, &scope(), &mut |target, input, _| {
            saved.push((target, input));
            Some("issued-resource".into())
        })
        .expect("declared resource read");
        assert_eq!(saved.len(), 1, "{tool}: {output}");
        assert_eq!(saved[0].0, ToolId::LocalFetch);
        assert_eq!(saved[0].1["queries"][0]["readProgress"]["offset"], 8);
        assert_eq!(
            output.pointer(pointer),
            Some(&json_fixture(r#"{"cursor": "issued-resource"}"#))
        );
    }
}

#[test]
fn removing_multiple_unavailable_related_requests_preserves_other_array_members() {
    let mut output = json!({"results":[{"index":0,"data":{"related":[
        Continuation::related(ToolId::LocalFetch,json_fixture(r#"{"path": "a"}"#)).build(),
        Continuation::related(ToolId::StructureSearch,json_fixture(r#"{"operation": "tree", "path": "."}"#)).build(),
        Continuation::related(ToolId::LocalFetch,json_fixture(r#"{"path": "b"}"#)).build()
    ]}}]});
    finalize(
        &mut output,
        ToolId::StructureSearch,
        &Scope {
            is_available: &|tool| tool == "structureSearch",
            ..scope()
        },
        &mut |_, _, _| panic!("related is not saved"),
    )
    .expect("filter unavailable");
    let related = output["results"][0]["data"]["related"].as_array().unwrap();
    assert_eq!(related.len(), 1);
    assert_eq!(related[0]["tool"], "structureSearch");
}

/// The one call a reply continues by is each row's next page; on a row with
/// none left, it is the window its call stopped before, or a reader of
/// `next` alone would take the cut listing as whole. A call that reads
/// something else on (commit files, a paused build) stays on its row.
#[test]
fn a_row_without_a_next_page_continues_by_the_window_its_call_stopped_before() {
    let call =
        |tool: ToolId| json!({"kind": "continue", "tool": tool.as_str(), "input": {"cursor": "c"}});
    let walks = |tool: ToolId, channels: &[&str]| {
        let next: serde_json::Map<String, Value> = channels
            .iter()
            .map(|channel| ((*channel).to_owned(), call(tool)))
            .collect();
        let reply = json!({"results": [{"index": 0, "data": {"next": next}}]});
        linear_walks(tool, &reply)
            .expect("declared calls")
            .into_iter()
            .filter_map(|path| path.last().cloned())
            .collect::<Vec<_>>()
    };
    for (tool, window) in [
        (ToolId::StructureSearch, "expandScan"),
        (ToolId::LspSearch, "nextImporterWindow"),
    ] {
        assert_eq!(walks(tool, &[window]), [window], "{tool:?}");
        assert_eq!(
            walks(tool, &[LINEAR_WALK, window]),
            [LINEAR_WALK],
            "{tool:?}"
        );
    }
    assert!(walks(ToolId::GhGetHistoryItem, &["continueCommitFiles"]).is_empty());
    assert_eq!(walks(ToolId::GhGetHistoryItem, &["files"]), ["files"]);
    assert!(walks(ToolId::GraphBuild, &["expandScan"]).is_empty());

    let reply = json!({"results": [
        {"index": 0, "data": {"next": {"expandScan": call(ToolId::StructureSearch)}}},
        {"index": 1, "data": {"next": {"nextPage": call(ToolId::StructureSearch)}}}
    ]});
    let paths = linear_walks(ToolId::StructureSearch, &reply).expect("declared calls");
    assert_eq!(
        paths
            .iter()
            .map(|path| path.last().unwrap().as_str())
            .collect::<Vec<_>>(),
        ["expandScan", "nextPage"]
    );
}
