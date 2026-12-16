use super::*;
use octocode_test_support::json_fixture;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

#[test]
fn a_complete_first_page_states_no_block_and_every_other_page_does() {
    let mut output = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "pagination": {
                            "unit": "items",
                            "offset": 0,
                            "length": 3,
                            "total": 3,
                            "hasMore": false
                        },
                        "files": [
                            {
                                "path": "a",
                                "pagination": {
                                    "unit": "lines",
                                    "offset": 0,
                                    "length": 2,
                                    "hasMore": false
                                }
                            }
                        ]
                    }
                },
                {
                    "index": 1,
                    "data": {
                        "pagination": {
                            "unit": "items",
                            "offset": 9,
                            "length": 3,
                            "total": 12,
                            "hasMore": false
                        }
                    }
                },
                {
                    "index": 2,
                    "data": {
                        "pagination": {"unit": "items", "offset": 0, "length": 9, "hasMore": true},
                        "next": {"nextPage": {"kind": "continue", "tool": "t", "input": {"cursor": "c"}}}
                    }
                },
                {
                    "index": 3,
                    "data": {
                        "pagination": {
                            "unit": "lines",
                            "offset": 4,
                            "length": 2,
                            "hasMore": false
                        }
                    }
                }
            ]
        }"#,
    );
    publish_rows(&mut output);
    let rows = output["results"].as_array().expect("rows");
    assert_eq!(
        rows[0]["data"],
        json_fixture(r#"{"files": [{"path": "a"}]}"#)
    );
    assert_eq!(
        rows[1]["data"]["pagination"],
        json_fixture(r#"{"offset": 9, "total": 12}"#)
    );
    // A list page that states no exact total states nothing: the reply's
    // `next` says more follows.
    assert!(rows[2]["data"].get("pagination").is_none(), "{}", rows[2]);
    // A text window keeps its unit and length: they are not the rows listed.
    assert_eq!(
        rows[3]["data"]["pagination"],
        json_fixture(
            r#"{
                "unit": "lines",
                "offset": 4,
                "length": 2
            }"#
        )
    );
}

#[test]
fn a_partial_page_states_it_once() {
    let mut output = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "isPartial": true,
                        "partialReasons": ["providerResultCap"],
                        "coverage": {"state": "partial"}
                    }
                },
                {
                    "index": 1,
                    "data": {
                        "isPartial": true,
                        "pagination": {
                            "offset": 0,
                            "total": 1000,
                            "countScope": "capped",
                            "hasMore": true
                        }
                    }
                },
                {
                    "index": 2,
                    "data": {
                        "isPartial": true,
                        "coverage": {"state": "partial", "reason": "x"}
                    }
                }
            ]
        }"#,
    );
    publish_rows(&mut output);
    let rows = output["results"].as_array().expect("rows");
    assert_eq!(
        rows[0]["data"],
        json_fixture(r#"{"partialReasons": ["providerResultCap"]}"#)
    );
    // A capped count is a floor, so it is not stated; with no reason beside
    // it, `isPartial` is what says the answer is incomplete.
    assert_eq!(
        rows[1]["data"],
        json_fixture(r#"{"isPartial": true}"#),
        "{}",
        rows[1]
    );
    // No other statement: isPartial stays, the state beside it goes.
    assert_eq!(
        rows[2]["data"],
        json_fixture(r#"{"isPartial": true, "coverage": {"reason": "x"}}"#)
    );
}

#[test]
fn a_section_block_that_counts_rows_states_no_unit() {
    // Like `pagination`, a named section's block that counts rows names no
    // unit (only text windows do) and no length (its rows are listed).
    let mut output = json_fixture(
        r#"{"results": [{"index": 0, "data": {"sectionPagination": {
            "files": {"unit": "items", "offset": 0, "length": 0, "total": 300, "countScope": "partial"},
            "patches": {"unit": "lines", "offset": 0, "length": 40, "total": 90}
        }}}]}"#,
    );
    publish_rows(&mut output);
    let blocks = &output["results"][0]["data"]["sectionPagination"];
    assert!(blocks["files"].get("unit").is_none(), "{output}");
    assert!(blocks["files"].get("length").is_none(), "{output}");
    assert_eq!(blocks["patches"]["unit"], "lines", "{output}");
    assert_eq!(blocks["patches"]["length"], 40, "{output}");
}

#[test]
fn reasons_the_rows_share_state_each_row_partial_once() {
    // The reasons every row states go to `shared.data`, which each row
    // reads: no row states `isPartial` beside them.
    let row = |path: &str| {
        json!({"isPartial": true, "partialReasons": ["parseRecovered"], "matchCount": 1,
            "files": [{"path": path, "matches": [{"line": 1, "value": "x"}]}]})
    };
    let output = crate::test_support::staged_response(
        ToolId::StructureSearch,
        vec![row("a.rs"), row("b.rs")],
    );
    for row in output["results"].as_array().expect("rows") {
        assert!(row["data"].get("isPartial").is_none(), "{output}");
    }
    assert_eq!(
        output["shared"]["data"]["partialReasons"],
        json_fixture(r#"["parseRecovered"]"#),
        "{output}"
    );
}

/// A listing's counts are stated on every page that carries them: a complete
/// page groups its rows by directory, so the count a claim cites is the
/// summary's, never a tally of the rows.
#[test]
fn a_listing_summary_is_stated_on_complete_paged_and_partial_pages() {
    let counts = json_fixture(r#"{"fileCount": 2, "dirCount": 1}"#);
    let mut output = json!({"results":[
        {"index":0,"data":{"files":[],"summary":counts}},
        {"index":1,"data":{"files":[],"summary":counts,
            "pagination":{"offset":0,"total":9,"hasMore":true}}},
        {"index":2,"data":{"files":[],"summary":counts,"partialReasons":["filesUnevaluated"]}},
    ]});
    publish_rows(&mut output);
    let rows = output["results"].as_array().expect("rows");
    for row in rows {
        assert_eq!(row["data"]["summary"], counts, "{row}");
    }
}

#[test]
fn section_maps_keep_only_the_blocks_with_more_to_read() {
    let mut output = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "sectionPagination": {
                            "files": {
                                "unit": "items",
                                "offset": 0,
                                "length": 1,
                                "total": 1,
                                "hasMore": false
                            },
                            "comments": {
                                "unit": "items",
                                "offset": 0,
                                "length": 0,
                                "total": 4,
                                "hasMore": true
                            },
                            "patches": {
                                "unit": "chars",
                                "offset": 0,
                                "length": 3,
                                "total": 9,
                                "hasMore": true,
                                "nextOffset": 3
                            }
                        }
                    }
                },
                {
                    "index": 1,
                    "data": {
                        "files": [
                            {
                                "path": "a.ts",
                                "patchPagination": {
                                    "unit": "chars",
                                    "offset": 0,
                                    "length": 3,
                                    "total": 3,
                                    "hasMore": false
                                }
                            }
                        ]
                    }
                }
            ]
        }"#,
    );
    publish_rows(&mut output);
    // A block that counts rows names no unit or length, as `pagination` does.
    assert_eq!(
        output["results"][0]["data"]["sectionPagination"],
        json_fixture(
            r#"{
                "comments": {
                    "offset": 0,
                    "total": 4
                },
                "patches": {
                    "unit": "chars",
                    "offset": 0,
                    "length": 3,
                    "total": 9
                }
            }"#
        )
    );
    assert_eq!(
        output["results"][1]["data"],
        json_fixture(r#"{"files": [{"path": "a.ts"}]}"#)
    );
}

/// A section read on one complete page states no block, as any complete
/// first page; an exact total larger than the page keeps its block, and a
/// loaded floor states none.
#[test]
fn a_complete_count_on_its_one_page_states_no_block() {
    let mut output = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "files": ["M +3 -1 a.md"],
                        "sectionPagination": {
                            "files": {
                                "unit": "files",
                                "offset": 0,
                                "length": 1,
                                "total": 1,
                                "countScope": "complete",
                                "hasMore": false
                            }
                        }
                    }
                },
                {
                    "index": 1,
                    "data": {
                        "pagination": {
                            "unit": "items",
                            "offset": 0,
                            "length": 30,
                            "total": 500,
                            "countScope": "complete",
                            "hasMore": false
                        }
                    }
                },
                {
                    "index": 2,
                    "data": {
                        "pagination": {
                            "unit": "items",
                            "offset": 0,
                            "length": 2,
                            "total": 2,
                            "countScope": "loaded",
                            "hasMore": false
                        }
                    }
                }
            ]
        }"#,
    );
    publish_rows(&mut output);
    assert_eq!(
        output["results"][0]["data"],
        json_fixture(r#"{"files": ["M +3 -1 a.md"]}"#)
    );
    assert_eq!(output["results"][1]["data"]["pagination"]["total"], 500);
    // A loaded floor is no exact total: the block states nothing.
    assert!(
        output["results"][2]["data"].get("pagination").is_none(),
        "{output}"
    );
}

#[test]
fn a_page_past_the_end_is_the_rows_out_of_range_status() {
    let mut output = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "status": "empty",
                    "data": {
                        "pagination": {
                            "unit": "items",
                            "offset": 25,
                            "length": 0,
                            "total": 25,
                            "hasMore": false,
                            "outOfRange": true
                        }
                    }
                },
                {
                    "index": 1,
                    "data": {
                        "pagination": {
                            "unit": "items",
                            "offset": 0,
                            "length": 5,
                            "total": 25,
                            "hasMore": true
                        }
                    }
                }
            ]
        }"#,
    );
    state_out_of_range(&mut output);
    assert_eq!(output["results"][0]["status"], "outOfRange");
    assert_eq!(
        output["results"][0]["data"]["pagination"],
        json_fixture(
            r#"{
                "unit": "items",
                "offset": 25,
                "length": 0,
                "total": 25,
                "hasMore": false
            }"#
        )
    );
    assert!(output["results"][1].get("status").is_none());
}

#[test]
fn zero_disclosures_are_absent_and_nonzero_ones_stay() {
    let mut output = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "isPartial": false,
                        "filesSkipped": 0,
                        "diagnostics": [],
                        "warnings": [],
                        "partialReasons": []
                    }
                },
                {
                    "index": 1,
                    "data": {
                        "isPartial": true,
                        "filesSkipped": 2,
                        "diagnostics": [{"message": "m"}]
                    }
                }
            ]
        }"#,
    );
    publish_rows(&mut output);
    assert_eq!(output["results"][0]["data"], json!({}));
    assert_eq!(output["results"][1]["data"]["filesSkipped"], 2);
    assert_eq!(output["results"][1]["data"]["isPartial"], true);
}

#[test]
fn a_structured_value_the_request_stated_is_an_echo_too() {
    let questions = json_fixture(r#"{"a": {"type": "noul"}}"#);
    let queries = [json!({"questions":questions})];
    let mut output = json!({"results":[{"index":0,"data":{
        "questions":questions,"resources":{},
    }}]});
    drop_echoes(ToolId::Clasify, &mut output, &queries, &[0]);
    assert_eq!(
        output["results"][0]["data"],
        json_fixture(r#"{"resources": {}}"#)
    );
}

#[test]
fn only_a_value_the_request_stated_unchanged_is_an_echo() {
    let queries = [
        json_fixture(r#"{"path": "src", "operation": "files"}"#),
        json_fixture(r#"{"path": "/abs/src"}"#),
    ];
    let mut output = json_fixture(
        r#"{
            "results": [
                {"index": 1, "data": {"path": "src", "operation": "tree"}},
                {"index": 0, "data": {"error": "bad input", "path": "src"}},
                {
                    "index": 2,
                    "data": {"path": "/abs/src", "operation": "files", "files": []}
                }
            ]
        }"#,
    );
    // Query positions 0 and 1 answer original rows 0 and 2; row 1 was rejected.
    drop_echoes(ToolId::LocalSearch, &mut output, &queries, &[0, 2]);
    assert_eq!(
        output["results"],
        json_fixture(
            r#"[
                {"index": 1, "data": {"path": "src", "operation": "tree"}},
                {"index": 0, "data": {"error": "bad input"}},
                {"index": 2, "data": {"operation": "files", "files": []}}
            ]"#
        )
    );
}
#[test]
fn a_commit_pinned_ref_drops_only_a_file_reads_commit_sha() {
    let sha = "8a6a9492d0bc897ebb455fc1ab6916fb34e7b55a";
    let queries = [json!({"owner":"o","repo":"r","ref":sha,"path":"a.rs"})];
    let mut read = json!({"results":[{"index":0,"data":{"commitSha":sha,"content":"x"}}]});
    drop_echoes(ToolId::GhGetFileContent, &mut read, &queries, &[0]);
    assert_eq!(
        read["results"][0]["data"],
        json_fixture(r#"{"content": "x"}"#)
    );

    let queries = [json!({"owner":"o","repo":"r","operation":"commit","ref":sha})];
    let mut commit = json!({"results":[{"index":0,"data":{"commitSha":sha,"message":"m"}}]});
    drop_echoes(ToolId::GhGetHistoryItem, &mut commit, &queries, &[0]);
    assert_eq!(commit["results"][0]["data"]["commitSha"], sha);
}

/// TC0b: what the response states once (`shared.data`) is an echo when every
/// row's query states it, so a fresh response drops it as each row would;
/// a value one query does not state stays, and the commit a pinned read
/// resolved to is its `ref`.
#[test]
fn a_shared_value_every_query_stated_is_an_echo_too() {
    let sha = "8a6a9492d0bc897ebb455fc1ab6916fb34e7b55a";
    let queries = [
        json!({"owner": "o", "repo": "r", "path": "a.md"}),
        json!({"owner": "o", "repo": "r", "path": "b.md"}),
    ];
    let mut read = json!({
        "results": [{"index": 0, "data": {"content": "1"}}, {"index": 1, "data": {"content": "2"}}],
        "shared": {"data": {"owner": "o", "repo": "r", "commitSha": sha}},
    });
    drop_echoes(ToolId::GhGetFileContent, &mut read, &queries, &[0, 1]);
    assert_eq!(read["shared"], json!({"data": {"commitSha": sha}}));
    let pinned = [
        json!({"owner": "o", "repo": "r", "path": "a.md", "ref": sha}),
        json!({"owner": "o", "repo": "r", "path": "b.md", "ref": sha}),
    ];
    drop_echoes(ToolId::GhGetFileContent, &mut read, &pinned, &[0, 1]);
    assert!(read.get("shared").is_none(), "{read}");
    let mixed = [
        json!({"owner": "o", "repo": "r", "path": "a.md"}),
        json!({"owner": "p", "repo": "r", "path": "b.md"}),
    ];
    let mut both = json!({
        "results": [{"index": 0, "data": {}}, {"index": 1, "data": {}}],
        "shared": {"data": {"owner": "o"}},
    });
    drop_echoes(ToolId::LocalSearch, &mut both, &mixed, &[0, 1]);
    assert_eq!(both["shared"], json!({"data": {"owner": "o"}}));
    // Every tool, a repository search included, leaves out the owner every
    // query stated.
    drop_echoes(ToolId::GhSearchRepo, &mut both, &queries, &[0, 1]);
    assert!(both.get("shared").is_none(), "{both}");
}

/// One completion rule: whatever a tool wrote, a served block states no
/// `hasMore` and no `countScope`; a `total` survives only when it is exact;
/// a block that then places no text window and counts nothing is absent.
#[test]
fn a_served_block_states_no_walk_and_only_an_exact_total() {
    for walk in LISTING_WALKS {
        for stated in [true, false] {
            let call = json!({"kind": "continue", "tool": "localSearch", "input": {"cursor": "c"}});
            let mut output = json!({"results": [
                {"index": 0, "data": {
                    "pagination": {"unit": "items", "offset": 0, "length": 1, "total": 9, "hasMore": stated},
                    "next": {walk: call},
                    "files": [{"path": "a", "pagination":
                        {"unit": "lines", "offset": 5, "length": 2, "hasMore": !stated}}]}},
                {"index": 1, "data": {
                    "pagination": {"unit": "items", "offset": 3, "length": 1, "total": 9,
                        "countScope": "loaded", "hasMore": stated},
                    "next": {"read": call},
                    "files": [{"path": "a", "pagination":
                        {"unit": "lines", "offset": 5, "length": 2, "hasMore": true}}]}}
            ]});
            publish_rows(&mut output);
            crate::test_support::checks::assert_one_completion_rule("localSearch", &output);
            let rows = &output["results"];
            // An exact count stays; a floor goes, and with it a row block
            // that states nothing else.
            assert_eq!(
                rows[0]["data"]["pagination"],
                json!({"offset": 0, "total": 9})
            );
            assert!(rows[1]["data"].get("pagination").is_none(), "{output}");
            // A text window keeps its place.
            for row in [0, 1] {
                assert_eq!(
                    rows[row]["data"]["files"][0]["pagination"],
                    json!({"unit": "lines", "offset": 5, "length": 2})
                );
            }
        }
    }
}

#[test]
fn a_capped_section_block_survives_publishing_and_publishing_again() {
    // The provider stopped the list short of its total: the block carries the
    // limit as evidence, so no pass may drop it as complete or empty.
    let mut once = json_fixture(
        r#"{"results": [{"index": 0, "data": {"sectionPagination": {"files": {
            "unit": "items", "offset": 0, "length": 3000, "total": 3500,
            "countScope": "partial", "hasMore": false,
            "terminalLimit": true, "providerLimit": {"reason": "providerFileLimit"}
        }}}}]}"#,
    );
    publish_rows(&mut once);
    let block = &once["results"][0]["data"]["sectionPagination"]["files"];
    assert_eq!(
        block["providerLimit"]["reason"], "providerFileLimit",
        "{once}"
    );
    let mut twice = once.clone();
    publish_rows(&mut twice);
    assert_eq!(once, twice);
}

/// What a fresh request's first page drops of a row is what its rows are
/// granted beside their share, in the unit they fill it in: the published
/// row's chars less those of the row without its echoes. A value the tool
/// changed is no echo and takes no room.
#[test]
fn a_rows_echo_chars_are_what_its_published_row_loses() {
    use crate::response::read_share::{echo_chars, published_chars};
    for (tool, query, data) in [
        (
            ToolId::LocalFetch,
            json!({"path": "src/lib.rs"}),
            json!({"path": "src/lib.rs", "content": "fn main() {}\n", "totalLines": 1}),
        ),
        (
            ToolId::GhGetFileContent,
            json!({"owner": "o", "repo": "r", "path": "a.md", "ref": "abc123"}),
            json!({"owner": "o", "repo": "r", "path": "a.md", "commitSha": "abc123", "content": "x", "totalLines": 1}),
        ),
    ] {
        let mut published = json!({"results": [{"index": 0, "data": data.clone()}]});
        drop_echoes(tool, &mut published, std::slice::from_ref(&query), &[0]);
        let kept = &published["results"][0]["data"];
        assert_ne!(kept, &data);
        assert_eq!(
            echo_chars(tool, &data, &query),
            published_chars(&data).row - published_chars(kept).row,
            "{tool:?} {data}"
        );
        assert!(echo_chars(tool, &data, &query) > 0);
    }
    assert_eq!(
        echo_chars(
            ToolId::LocalFetch,
            &json!({"path": "./src/lib.rs", "content": "x", "totalLines": 1}),
            &json!({"path": "src/lib.rs"})
        ),
        0
    );
}

/// What [`echo_units`] measures is exactly what [`drop_echoes`] removes from
/// the compact rendering: a fresh page is sized without copying it.
#[test]
fn echo_units_are_what_dropping_the_echoes_removes() {
    use octocode_engine::json_size::utf16_units;
    let sha = "8a6a9492d0bc897ebb455fc1ab6916fb34e7b55a";
    let questions = json_fixture(r#"{"a": {"type": "noul"}}"#);
    let cases = [
        (
            ToolId::GhGetFileContent,
            vec![
                json!({"owner": "o", "repo": "r", "path": "a.md", "ref": sha}),
                json!({"owner": "o", "repo": "r", "path": "b.md", "ref": sha}),
            ],
            vec![0, 1],
            json!({
                "results": [
                    {"index": 0, "data": {"path": "a.md", "content": "é\u{1F600}\"\n", "commitSha": sha}},
                    {"index": 1, "data": {"path": "b.md"}},
                ],
                "shared": {"data": {"owner": "o", "repo": "r", "commitSha": sha}},
                "next": {"x": 1},
            }),
        ),
        (
            ToolId::GhGetFileContent,
            vec![
                json!({"owner": "o", "repo": "r", "path": "a.md"}),
                json!({"owner": "p", "repo": "r", "path": "b.md"}),
            ],
            vec![0, 1],
            json!({
                "shared": {"data": {"owner": "o", "repo": "r"}},
                "results": [
                    {"index": 0, "data": {"content": "1", "path": "a.md"}},
                    {"index": 1, "data": {"content": "2"}},
                ],
            }),
        ),
        (
            ToolId::GhGetFileContent,
            vec![json!({"owner": "o", "repo": "r", "path": "a.md"})],
            vec![0],
            json!({"shared": {"data": {"owner": "o"}}, "results": [{"index": 0, "data": {}}]}),
        ),
        (
            ToolId::LocalSearch,
            vec![
                json!({"path": "src", "operation": "files"}),
                json!({"path": "/abs/src"}),
            ],
            vec![0, 2],
            json!({"results": [
                {"index": 1, "data": {"path": "src", "operation": "tree"}},
                {"index": 0, "data": {"error": "bad input", "path": "src"}},
                {"index": 2, "data": {"path": "/abs/src", "operation": "files", "files": []}},
            ]}),
        ),
        (
            ToolId::Clasify,
            vec![json!({"questions": questions, "resources": {"r1": "src/a.rs", "r2": "b"}})],
            vec![0],
            json!({"results": [{"index": 0, "data": {
                "questions": questions,
                "resources": {
                    "r1": {"source": "src/a.rs", "lines": 3},
                    "r2": {"source": "b"},
                    "r3": {"source": "c"},
                },
            }}]}),
        ),
        (
            ToolId::LocalFetch,
            vec![json!({"path": "src/lib.rs"})],
            vec![0],
            json!({"results": [{"index": 0, "data": {"path": "src/lib.rs"}}]}),
        ),
        (ToolId::LocalFetch, vec![], vec![], json!({"results": []})),
    ];
    let mut removed_any = false;
    for (tool, queries, rows, structured) in cases {
        let mut published = structured.clone();
        drop_echoes(tool, &mut published, &queries, &rows);
        let units = echo_units(tool, &structured, &queries, &rows);
        removed_any |= units > 0;
        assert_eq!(
            utf16_units(&structured).unwrap() - units,
            utf16_units(&published).unwrap(),
            "{tool:?} {structured} -> {published}"
        );
    }
    assert!(removed_any);
}

/// A run or a job read on a fresh page drops what echoes its call but keeps
/// what its own output branch requires (`runId`), so the published reply
/// validates against its own schema (pallets/flask run 48678934728).
#[test]
fn a_run_or_job_read_keeps_the_members_its_branch_requires() {
    let run = 48_678_934_728_u64;
    let job = 136_000_000_001_u64;
    for query in [
        json!({"operation": "workflowRun", "owner": "pallets", "repo": "flask", "runId": run}),
        json!({"operation": "workflowRun", "owner": "pallets", "repo": "flask", "runId": run, "jobId": job}),
    ] {
        let mut data = json!({"owner": "pallets", "repo": "flask", "runId": run});
        if query.get("jobId").is_some() {
            data["jobId"] = json!(job);
        }
        let mut reply = json!({"results": [{"index": 0, "data": data}]});
        crate::contracts::validate_output("ghGetHistoryItem", &reply).expect("valid before");
        drop_echoes(
            ToolId::GhGetHistoryItem,
            &mut reply,
            std::slice::from_ref(&query),
            &[0],
        );
        assert_eq!(
            reply["results"][0]["data"],
            json!({"runId": run}),
            "{query}"
        );
        crate::contracts::validate_output("ghGetHistoryItem", &reply)
            .unwrap_or_else(|error| panic!("{query}: {error:?}"));
    }
}

/// The object branches a row's `data` may take, each with its own and its
/// parents' `required` and `properties`, through references and unions.
fn data_branches(schema: &Value, defs: &Value, depth: usize) -> Vec<Map<String, Value>> {
    let schema = crate::contracts::resolve_ref(schema, defs);
    let Some(own) = schema.as_object() else {
        return Vec::new();
    };
    let mut base = Map::new();
    for key in ["properties", "required"] {
        if let Some(value) = own.get(key) {
            base.insert(key.into(), value.clone());
        }
    }
    let merge = |into: &Map<String, Value>, part: &Map<String, Value>| {
        let mut merged = into.clone();
        let mut properties = merged
            .get("properties")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        properties.extend(
            part.get("properties")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
        );
        let mut required: Vec<Value> = merged
            .get("required")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for name in part
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if !required.contains(name) {
                required.push(name.clone());
            }
        }
        merged.insert("properties".into(), Value::Object(properties));
        merged.insert("required".into(), Value::Array(required));
        merged
    };
    let mut out = vec![base];
    if depth > 12 {
        return out;
    }
    for part in own
        .get("allOf")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let parts = data_branches(part, defs, depth + 1);
        out = out
            .iter()
            .flat_map(|have| parts.iter().map(|part| merge(have, part)))
            .collect();
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(branches) = own.get(key).and_then(Value::as_array) {
            let parts: Vec<_> = branches
                .iter()
                .flat_map(|branch| data_branches(branch, defs, depth + 1))
                .collect();
            out = out
                .iter()
                .flat_map(|have| parts.iter().map(|part| merge(have, part)))
                .collect();
        }
    }
    out
}

/// The least value `schema` admits: its const or first enum member, each
/// required member of an object, the fewest items a list needs.
fn least_value(schema: &Value, defs: &Value, depth: usize) -> Option<Value> {
    if depth > 12 {
        return None;
    }
    let schema = crate::contracts::resolve_ref(schema, defs);
    if let Some(value) = schema.get("const") {
        return Some(value.clone());
    }
    if let Some(first) = schema
        .get("enum")
        .and_then(Value::as_array)
        .and_then(|all| all.first())
    {
        return Some(first.clone());
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(branches) = schema.get(key).and_then(Value::as_array) {
            return branches
                .iter()
                .find_map(|branch| least_value(branch, defs, depth + 1));
        }
    }
    if let Some(parts) = schema.get("allOf").and_then(Value::as_array) {
        let mut merged = Map::new();
        for part in parts {
            match least_value(part, defs, depth + 1)? {
                Value::Object(members) => merged.extend(members),
                other => return Some(other),
            }
        }
        return Some(Value::Object(merged));
    }
    let kind = match schema.get("type") {
        Some(Value::String(kind)) => kind.as_str(),
        Some(Value::Array(kinds)) => kinds
            .iter()
            .filter_map(Value::as_str)
            .find(|kind| *kind != "null")?,
        _ if schema.get("properties").is_some() => "object",
        _ => return Some(json!({})),
    };
    let least = |key: &str| schema.get(key).and_then(Value::as_u64).unwrap_or(0);
    Some(match kind {
        "string" => json!("x".repeat(usize::try_from(least("minLength").max(1)).ok()?)),
        "integer" | "number" => json!(
            schema
                .get("minimum")
                .and_then(Value::as_i64)
                .unwrap_or(1)
                .max(0)
        ),
        "boolean" => json!(true),
        "null" => Value::Null,
        "array" => {
            let item = schema.get("items").map_or(Some(json!("x")), |items| {
                least_value(items, defs, depth + 1)
            })?;
            Value::Array(vec![item; usize::try_from(least("minItems")).ok()?])
        }
        _ => {
            let mut members = Map::new();
            for name in schema
                .get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let name = name.as_str()?;
                let member = schema
                    .pointer(&format!("/properties/{name}"))
                    .unwrap_or(&Value::Null);
                members.insert(name.into(), least_value(member, defs, depth + 1)?);
            }
            Value::Object(members)
        }
    })
}

/// Every tool's fresh reply validates against its own schema once its echoes
/// are dropped, and restates only what it cannot do without: taking out any
/// one echo left makes every form refuse the row. Each data branch's least
/// row, and its row with every member it declares (a run's `pullRequests`
/// numbers beside another form's records), with every member the query
/// declares stated by the call too.
#[test]
fn every_tool_s_fresh_reply_validates_and_restates_only_what_it_needs() {
    let mut swept = 0;
    for tool in ToolId::ALL {
        let contract = crate::contracts::tool_contract(tool).expect("embedded contract");
        let schema = &contract["outputSchema"];
        let defs = &schema["$defs"];
        let datas: Vec<&Value> = crate::contracts::property_schemas(schema, defs, "results")
            .into_iter()
            .flat_map(|results| crate::contracts::item_schemas(results, defs))
            .flat_map(|row| crate::contracts::property_schemas(row, defs, "data"))
            .collect();
        let branches: Vec<Map<String, Value>> = datas
            .iter()
            .flat_map(|data| data_branches(data, defs, 0))
            .collect();
        let required_of = |branch: &Map<String, Value>| -> Vec<String> {
            branch
                .get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        let valid = |row: &Value| {
            crate::contracts::validate_output(
                tool.as_str(),
                &json!({"results": [{"index": 0, "data": row}]}),
            )
            .is_ok()
        };
        for (branch, whole) in branches
            .iter()
            .flat_map(|branch| [(branch, false), (branch, true)])
        {
            let properties = branch
                .get("properties")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let required = required_of(branch);
            let mut row = Map::new();
            for name in &required {
                let Some(value) = properties
                    .get(name)
                    .and_then(|member| least_value(member, defs, 0))
                else {
                    continue;
                };
                row.insert(name.clone(), value);
            }
            if !valid(&Value::Object(row.clone())) {
                continue;
            }
            let operation = row
                .get("operation")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let asked = |name: &str| {
                tool.echo_query_field(name, operation.as_deref())
                    .filter(|field| crate::contracts::query_declares(tool, field))
                    .map(str::to_owned)
            };
            // Every member the call may state, the row restates; the whole row
            // states the branch's other members too.
            for (name, member) in &properties {
                if row.contains_key(name) || !(whole || asked(name).is_some()) {
                    continue;
                }
                if let Some(value) = least_value(member, defs, 0) {
                    row.insert(name.clone(), value);
                    if !valid(&Value::Object(row.clone())) {
                        row.shift_remove(name);
                    }
                }
            }
            let mut query = Map::new();
            for (name, value) in &row {
                if let Some(field) = asked(name) {
                    query.insert(field, value.clone());
                }
            }
            if query.is_empty() {
                continue;
            }
            let query = Value::Object(query);
            let mut reply = json!({"results": [{"index": 0, "data": row.clone()}]});
            drop_echoes(tool, &mut reply, std::slice::from_ref(&query), &[0]);
            let published = &reply["results"][0]["data"];
            assert!(
                valid(published),
                "{tool:?}: {} -> {published} fails its schema",
                Value::Object(row.clone())
            );
            // Each echo left is one no form accepts the row without.
            for (name, value) in published.as_object().into_iter().flatten() {
                if asked(name).is_none_or(|field| query.get(field) != Some(value)) {
                    continue;
                }
                let mut without = published.clone();
                if let Some(data) = without.as_object_mut() {
                    data.shift_remove(name);
                }
                assert!(
                    !valid(&without),
                    "{tool:?}: {name} echoes the call and the row stands without it: {published}"
                );
            }
            swept += 1;
        }
    }
    assert!(swept >= ToolId::ALL.len(), "swept {swept} branches");
}

/// A run read of a pull request's run holds the run's `pullRequests` numbers,
/// the member another form requires as records: `runId` stays, because no
/// form accepts the row without it.
#[test]
fn a_run_that_names_its_pull_requests_keeps_its_run_id() {
    let query = json!({"operation": "workflowRun", "owner": "o", "repo": "r", "runId": 7});
    let mut reply = json!({"results": [{"index": 0, "data": {
        "runId": 7, "status": "completed", "pullRequests": [12],
    }}]});
    drop_echoes(
        ToolId::GhGetHistoryItem,
        &mut reply,
        std::slice::from_ref(&query),
        &[0],
    );
    assert_eq!(reply["results"][0]["data"]["runId"], 7, "{reply}");
    crate::contracts::validate_output("ghGetHistoryItem", &reply).expect("a valid run reply");
}

/// Every field the contract types as a page block, by name: `false` for one
/// block, `true` for a map of named blocks.
fn declared_blocks() -> BTreeMap<String, bool> {
    let is_block = |schema: &Value| schema["title"] == "Pagination";
    let mut blocks = BTreeMap::new();
    for tool in ToolId::ALL {
        let schema = &crate::contracts::tool_contract(tool).expect("contract")["outputSchema"];
        let defs = &schema["$defs"];
        let mut open = vec![schema];
        let mut seen = BTreeSet::new();
        while let Some(node) = open.pop() {
            let node = crate::contracts::resolve_ref(node, defs);
            if !seen.insert(std::ptr::from_ref(node)) {
                continue;
            }
            match node {
                Value::Array(items) => open.extend(items),
                Value::Object(fields) => {
                    let properties = fields.get("properties").and_then(Value::as_object);
                    for (name, property) in properties.into_iter().flatten() {
                        let holds = |schemas: Vec<&Value>| {
                            schemas
                                .into_iter()
                                .any(|schema| is_block(crate::contracts::resolve_ref(schema, defs)))
                        };
                        if holds(vec![property]) {
                            blocks.insert(name.clone(), false);
                        } else if holds(crate::contracts::additional_schemas(property, defs)) {
                            blocks.insert(name.clone(), true);
                        }
                    }
                    open.extend(fields.values());
                }
                _ => {}
            }
        }
    }
    blocks
}

/// The contract decides which fields are page blocks, and the publisher
/// serves every one of them: what shaping kept in a block (`hasMore`, a
/// cursor) never reaches the caller, whose schema refuses it.
#[test]
fn every_block_the_contract_declares_is_served() {
    let declared = declared_blocks();
    assert!(declared.values().any(|map| *map), "{declared:?}");
    assert!(declared.values().any(|map| !*map), "{declared:?}");
    let served = json!({"unit": "chars", "offset": 0, "length": 5, "total": 9});
    for (name, map) in declared {
        let mut shaped = served.clone();
        shaped["hasMore"] = json!(true);
        shaped["nextOffset"] = json!(5);
        shaped["nextPage"] = json!(2);
        let of = |block: Value| if map { json!({"body": block}) } else { block };
        // On the row itself and on a row nested in it.
        let mut output = json!({"results": [{"index": 0, "data": {
            &name: of(shaped.clone()), "rows": [{ &name: of(shaped) }]
        }}]});
        publish_rows(&mut output);
        assert_eq!(
            output["results"][0]["data"],
            json!({ &name: of(served.clone()), "rows": [{ &name: of(served.clone()) }] }),
            "{name}"
        );
    }
}
