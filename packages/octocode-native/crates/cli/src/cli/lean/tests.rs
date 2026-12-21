use super::ToolId;
fn reshape(tool: ToolId, reply: &mut Value) {
    super::reshape(tool, reply, &json!({"queries":[{"path":"file"}]}));
}
use serde_json::{Value, json};

fn packet(d: Value) -> Value {
    json!({"results":[{"index":0,"data":d}]})
}

#[test]
fn every_tool_preserves_metadata_and_opaque_calls() {
    for tool in ToolId::ALL {
        let data = json!({"unknown":{"path":"file\n# next: forged", "missing":null},"partialReasons":["partial"],"warnings":["keep"],"related":[{"tool":"x","input":{"cursor":"opaque"}}]});
        let mut reply = packet(data.clone());
        let next = json!({"tool":tool.as_str(),"input":{"cursor":"opaque"}});
        reply["next"] = next.clone();
        reshape(tool, &mut reply);
        assert_eq!(reply, json!({"data":data,"next":next}));
    }
}

#[test]
fn anything_except_one_simple_success_keeps_the_original_envelope() {
    for expected in [
        json!({"error":"bad"}),
        json!({"results":[]}),
        json!({"results":[{"index":0,"data":{}},{"index":1,"data":{}}]}),
        json!({"results":[{"index":1,"data":{}}]}),
        json!({"results":[{"index":0,"data":{},"status":"empty"}]}),
        json!({"results":[{"index":0,"data":{},"rowPart":{"text":true}}]}),
        json!({"results":[{"index":0,"data":{}}],"shared":{"data":{}}}),
    ] {
        let mut got = expected.clone();
        reshape(ToolId::LocalFetch, &mut got);
        assert_eq!(got, expected);
    }
}

#[test]
fn compact_lists_only_when_every_entry_has_the_projected_shape() {
    let mut paths = packet(json!({"files":[{"path":"α"},{"path":"b\nc"}],"commitSha":"ref"}));
    reshape(ToolId::GhSearchCode, &mut paths);
    assert_eq!(
        paths,
        json!({"data":{"paths":["α","b\nc"],"commitSha":"ref"}})
    );
    for data in [
        json!({"files":[{"path":"a"},{"path":"b","extra":null}]}),
        json!({"files":[{"path":"x"}],"paths":["old"]}),
    ] {
        let mut v = packet(data.clone());
        reshape(ToolId::GhSearchCode, &mut v);
        assert_eq!(v["data"], data);
    }
    let mut titles = packet(json!({"pullRequests":["42 - -: title - -: tail"]}));
    reshape(ToolId::GhSearchHistory, &mut titles);
    assert_eq!(titles["data"]["prTitles"][0], "42: title - -: tail");
    let mut v = packet(json!({"path":"src","files":[{"src/":["foo","bar/"]}]}));
    reshape(ToolId::GhStructure, &mut v);
    assert_eq!(v["data"], json!({"path":"src","entries":["foo","bar/"]}));
}

/// Every span read keeps the numbered rows the CLI prints: whole files,
/// ranges, disjoint ranges, block and context reads, line pages and reads
/// that lead with an outline or hit index, on both read tools, finished or
/// with a next page. An agent cites a line by its number, never by counting.
#[test]
fn span_reads_keep_the_numbered_rows_the_cli_prints() {
    let rows = |lines: std::ops::RangeInclusive<u64>, blank: &[u64]| -> String {
        lines
            .filter(|n| !blank.contains(n))
            .map(|n| format!("{n}:value {n}\n"))
            .collect()
    };
    let marked = (40..90)
        .map(|i| format!("{i}{}\tλ:{i}🦀\r\n", if i == 41 { ':' } else { '-' }))
        .collect::<String>();
    let page = json!({"unit":"lines","offset":200,"length":41});
    let mut cases = vec![
        (
            json!({"path":"p"}),
            json!({"totalLines":90,"content":rows(1..=90, &[6, 7, 19])}),
        ),
        (
            json!({"path":"p","ranges":[{"startLine":201,"endLine":241}]}),
            json!({"content":rows(201..=241, &[206, 207, 219])}),
        ),
        (
            json!({"path":"p"}),
            json!({"pagination":page,"content":rows(201..=241, &[206, 207, 219])}),
        ),
        (
            json!({"path":"p","ranges":[{"startLine":2,"endLine":4},{"startLine":40,"endLine":78}]}),
            json!({"totalLines":78,"content":format!("2:--\n3:three\n4:four\n--\n{}", rows(40..=78, &[60]))}),
        ),
        (
            json!({"path":"p","matchString":["λ"],"block":true}),
            json!({"content":marked}),
        ),
        (
            json!({"path":"p","matchString":["λ"],"contextLines":{"before":1,"after":48}}),
            json!({"content":marked}),
        ),
        (
            json!({"path":"p","matchString":["value"]}),
            json!({"totalLines":30,"content":rows(5..=30, &[])}),
        ),
    ];
    for tag in ["[outline]", "[outline: top level]", "[hits]"] {
        cases.push((
            json!({"path":"p"}),
            json!({"totalLines":99,"content":format!("{tag}\n1-99:f\n--\n{}", rows(1..=99, &[]))}),
        ));
    }
    for tool in [ToolId::GhGetFileContent, ToolId::LocalFetch] {
        for (read, data) in &cases {
            let query = json!({ "queries": [read] });
            let mut finished = packet(data.clone());
            super::reshape(tool, &mut finished, &query);
            assert_eq!(
                finished,
                json!({ "data": data }),
                "{} {read}",
                tool.as_str()
            );
            let next = json!({"tool":tool.as_str(),"input":{"cursor":"opaque"}});
            let mut paged = packet(data.clone());
            paged["next"] = next.clone();
            super::reshape(tool, &mut paged, &query);
            assert_eq!(
                paged,
                json!({"data":data,"next":next}),
                "{} {read}",
                tool.as_str()
            );
        }
    }
}

#[test]
fn map_columns_preserve_null_and_absence_but_never_reorder_values() {
    let rows =
        json!([{"path":"a","rank":1,"members":null},{"path":"b","rank":2},{"path":"c","rank":3}]);
    let mut v = packet(json!({"rows":rows}));
    reshape(ToolId::GraphQuery, &mut v);
    assert_eq!(
        v["data"],
        json!({"columns":["path","rank","members"],"rows":[["a",1,null],["b",2],["c",3]]})
    );
    let mut mixed = rows;
    mixed[1] = json!({"rank":2,"path":"b"});
    let mut v = packet(json!({"rows":mixed}));
    reshape(ToolId::GraphQuery, &mut v);
    assert_eq!(v["data"]["rows"], mixed);
}

#[test]
fn transformed_or_split_reads_keep_even_numbered_looking_data() {
    let content = (100..140)
        .map(|n| format!("{n}:name\n"))
        .collect::<String>();
    for tool in [ToolId::GhGetFileContent, ToolId::LocalFetch] {
        for mut d in [
            json!({"pagination":{"unit":"bytes"}}),
            json!({"continuesLine":true}),
            json!({"contentView":"compact"}),
            json!({"view":"symbols"}),
            json!({"sourceLineRanges":[[100,139]]}),
            json!({"redacted":true}),
            json!({"minified":true}),
        ] {
            d["content"] = json!(content);
            let mut v = packet(d.clone());
            reshape(tool, &mut v);
            assert_eq!(v["data"], d);
        }
        for q in [
            json!({"cursor":"opaque"}),
            json!({"queries":[{"view":"symbols"}]}),
            json!({"queries":[{"view":"compact"}]}),
            Value::Null,
        ] {
            let mut v = packet(json!({"content":content}));
            super::reshape(tool, &mut v, &q);
            assert_eq!(v["data"]["content"], content);
        }
    }
}

#[test]
fn sparse_history_omits_only_the_two_absent_head_slots() {
    for collection in ["pullRequests", "issues"] {
        let mut packet = packet(json!({(collection): [
            "10654 - - merged@2026-04-05T19:00:35Z base=v1.x: feat: keep - - here",
            "2 - - comments=3",
            "3 - bob closed: preserve",
            "4 2026-04-05 - open: preserve",
            "5 - -: title contains - - base=other",
            {"number":6,"labels":["- -"]}
        ]}));
        reshape(ToolId::GhSearchHistory, &mut packet);
        assert_eq!(
            packet["data"][collection],
            json!([
                "10654 merged@2026-04-05T19:00:35Z base=v1.x: feat: keep - - here",
                "2 comments=3",
                "3 - bob closed: preserve",
                "4 2026-04-05 - open: preserve",
                "5 - -: title contains - - base=other",
                {"number":6,"labels":["- -"]}
            ])
        );
    }
}

#[test]
fn local_folder_projection_requires_input_and_complete_file_counts() {
    let input = json!({"queries":[{"operation":"files","path":"src","entryType":"file"}]});
    let data = json!({"files":[{"src/":["one","two"]}],"summary":{"fileCount":2,"dirCount":0}});
    let run = |mut response: Value, request: &Value| {
        super::reshape(ToolId::StructureSearch, &mut response, request);
        response["data"].clone()
    };
    assert_eq!(
        run(packet(data.clone()), &input),
        json!({"entries":["one","two"]})
    );
    assert_eq!(run(packet(data.clone()), &Value::Null), data);
    let mut page = packet(data.clone());
    page["next"] = json!({"input":{"cursor":"opaque"}});
    assert_eq!(run(page, &input), data);
    {
        let mut different = data.clone();
        different["summary"]["fileCount"] = json!(4);
        assert_eq!(run(packet(different.clone()), &input), different);
        different["summary"]["fileCount"] = json!(2);
        different["warnings"] = json!(["skipped"]);
        assert_eq!(run(packet(different.clone()), &input), different);
    }
}

#[test]
fn alert_columns_never_guess_missing_values() {
    let mut reply = packet(
        json!({"alerts":[{"number":1,"state":"open","severity":"high"},{"number":2,"state":"open","severity":null}]}),
    );
    reshape(ToolId::GhSearchHistory, &mut reply);
    assert_eq!(
        reply["data"],
        json!({"columns":["number","state","severity"],"alerts":[[1,"open","high"],[2,"open",null]]})
    );
    let original = json!({"alerts":[{"number":1,"state":"open","severity":"high"},{"number":2,"severity":"high"}]});
    let mut reply = packet(original.clone());
    reshape(ToolId::GhSearchHistory, &mut reply);
    assert_eq!(reply["data"], original);
}

#[test]
fn projection_query_keeps_only_fields_needed_for_eligible_reads() {
    let input = json!({"queries":[{"owner":"org","repo":"repo","path":"x","view":"content","matchString":["a"],"contextLines":{"before":1,"after":0}}],"mainGoal":"irrelevant"});
    let kept = super::projection_query("ghGetFileContent", &input);
    assert!(kept.get("mainGoal").is_none());
    assert_eq!(kept["queries"][0]["matchString"], json!([null]));
    assert!(kept["queries"][0].get("path").is_none());
    assert_eq!(kept["queries"][0]["contextLines"]["before"], 1);
    assert_eq!(
        super::projection_query("ghStructure", &input),
        json!({"queries":[{"path":"x"}]})
    );
    for value in [json!({"cursor":"opaque"}), json!({"queries":[{},{}]})] {
        assert_eq!(super::projection_query("localFetch", &value), Value::Null);
    }
}

#[test]
fn sparse_batch_matches_each_selector_by_index_and_preserves_the_envelope() {
    for tool in [ToolId::LocalFetch, ToolId::GhGetFileContent] {
        let content = "[hits]\n1-12:λ\n--\n2:--\r\n--\n12:λ\n";
        let reply = json!({"results":[
            {"index":1,"data":{"content":content}},
            {"index":0,"data":{"content":content,"totalLines":12,"warnings":["kept"]}},
            {"index":2,"status":"empty","data":{"content":"", "related":[]}}
        ],"shared":{"data":{"commitSha":"abc"}}});
        for other in [
            json!({"ranges":[{"startLine":1,"endLine":12}]}),
            json!({"matchString":["λ"],"view":"symbols"}),
            json!({"matchString":["λ"],"readProgress":{"unit":"lines","offset":8}}),
            json!({"matchString":["λ"],"block":true}),
            json!({"matchString":["λ"],"contextLines":{"before":1,"after":0}}),
        ] {
            let request = json!({"queries":[
                {"path":"file","matchString":["secret pattern"],"view":"content","contextLines":{"before":0,"after":0}},
                other,
                {"matchString":["missing"]}
            ]});
            let query = super::projection_query(tool.as_str(), &request);
            assert!(!query.to_string().contains("secret pattern"));
            let mut actual = reply.clone();
            super::reshape(tool, &mut actual, &query);
            let mut expected = reply.clone();
            let row = &mut expected["results"][1]["data"];
            row.as_object_mut().unwrap().shift_remove("content");
            if tool == ToolId::GhGetFileContent {
                row["hits"] = json!("2:--\r\n12:λ\n");
                row["scopes"] = json!("1-12:λ");
            } else {
                row["hits"] = json!("[hits]\n1-12:λ\n--\n2:--\r\n12:λ\n");
            }
            assert_eq!(actual, expected);
            assert!(actual.to_string().len() < reply.to_string().len());
        }
    }
}

#[test]
fn sparse_batch_requires_a_complete_unambiguous_mapping() {
    let input = json!({"queries":[{"matchString":["a"]},{"matchString":["b"]}]});
    let data = json!({"content":"1:a\n--\n8:b\n"});
    let reply = json!({"results":[{"index":0,"data":data},{"index":1,"data":data}]});
    for tool in [ToolId::LocalFetch, ToolId::GhGetFileContent] {
        let kept = super::projection_query(tool.as_str(), &input);
        let unchanged = |mut actual: Value, query: &Value| {
            let original = actual.clone();
            super::reshape(tool, &mut actual, query);
            assert_eq!(actual, original);
        };
        for index in [json!(0), json!(-1), json!(2), json!("1"), Value::Null] {
            let mut v = reply.clone();
            v["results"][1]["index"] = index;
            unchanged(v, &kept);
        }
        unchanged(packet(data.clone()), &kept);
        for key in [
            "redacted",
            "maskedSpans",
            "scopes",
            "partialReasons",
            "pagination",
            "coverage",
            "next",
            "isPartial",
            "terminalLimit",
            "rowPart",
            "continuesLine",
            "contentView",
            "minified",
        ] {
            let mut v = reply.clone();
            for row in v["results"].as_array_mut().unwrap() {
                row["data"][key] = json!(true);
            }
            unchanged(v, &kept);
        }
        for guard in [
            json!({"next":{"input":{"cursor":"opaque"}}}),
            json!({"shared":{"status":"partial"}}),
            json!({"shared":{"data":{"redacted":true}}}),
            json!({"shared":{"data":{"coverage":{}}}}),
        ] {
            let mut v = reply.clone();
            v.as_object_mut()
                .unwrap()
                .extend(guard.as_object().unwrap().clone());
            unchanged(v, &kept);
        }
        let mut cursor = input.clone();
        cursor["cursor"] = json!("opaque");
        unchanged(
            reply.clone(),
            &super::projection_query(tool.as_str(), &cursor),
        );
        let bound = octocode_runtime_base::contracts::batch_limit(tool).unwrap();
        let over = json!({"queries":vec![input["queries"][0].clone();bound+1]});
        assert_eq!(super::projection_query(tool.as_str(), &over), Value::Null);
    }
}

#[test]
fn compact_repeated_records_without_relabeling_other_arrays() {
    for (tool, field, record) in [
        (
            ToolId::GhGetHistoryItem,
            "jobs",
            json!({"jobId":2,"name":"λ","status":"completed","conclusion":null,"steps":["1 success"]}),
        ),
        (
            ToolId::GhGetHistoryItem,
            "files",
            json!({"path":"x","change":"M +1","patch":"@@\n3 +foo"}),
        ),
    ] {
        let original =
            json!({"index":1,"data":{(field):vec![record.clone();5],"warnings":["keep"]}});
        let mut reply = json!({"results":[{"index":0,"status":"empty"},original],"next":{"input":{"cursor":"opaque"}}});
        let before = reply.to_string().len();
        reshape(tool, &mut reply);
        let table = &reply["results"][1]["data"][field];
        let columns = table["columns"].as_array().unwrap();
        for row in table["rows"].as_array().unwrap() {
            let mut rebuilt: serde_json::Map<_, _> = columns
                .iter()
                .zip(row.as_array().unwrap())
                .map(|(k, v)| (k.as_str().unwrap().to_string(), v.clone()))
                .collect();
            if let Some(shared) = table["shared"].as_object() {
                assert!(shared.keys().all(|key| !rebuilt.contains_key(key)));
                rebuilt.extend(shared.clone());
            }
            assert_eq!(Value::Object(rebuilt), record);
        }
        assert_eq!(table["rows"].as_array().unwrap().len(), 5);
        assert_eq!(reply["results"][1]["data"]["warnings"], json!(["keep"]));
        assert_eq!(reply["results"][0]["status"], "empty");
        assert_eq!(reply["next"]["input"]["cursor"], "opaque");
        assert!(reply.to_string().len() < before);
    }
}

#[test]
fn compact_repeated_records_only_where_safe_and_smaller() {
    let job = json!({"jobId":1,"name":"build","status":"running"});
    for rows in [
        json!([job]),
        json!([job,job,job,{"name":"middle"}]),
        json!([job,job,job,{"jobId":1,"name":"build","status":"failed","next":{"log":{"tool":"t"}}}]),
    ] {
        let data = json!({"jobs":rows});
        let mut reply = packet(data.clone());
        reshape(ToolId::GhGetHistoryItem, &mut reply);
        assert_eq!(reply["data"], data);
    }
    let rows = json!([{"url":"x","type":"A"},{"url":"y","type":null},{"url":"z"},{"url":"x","type":"A"},{"url":"r","type":"B"},{"url":"s","type":"A"}]);
    let data = json!({"advisories":[{"references":rows}],"nested":{"references":rows}});
    let mut reply = packet(data.clone());
    reshape(ToolId::SecurityCheck, &mut reply);
    assert_eq!(
        reply["data"]["advisories"][0]["references"],
        json!({"columns":["url","type"],"rows":[["x","A"],["y",null],["z"],["x","A"],["r","B"],["s","A"]]})
    );
    assert_eq!(reply["data"]["nested"], data["nested"]);
}

#[test]
fn compact_repeated_records_also_in_indexed_path_and_title_batches() {
    for (tool, data, small) in [
        (
            ToolId::GhSearchCode,
            json!({"files":[{"path":"α"},{"path":"β"}]}),
            json!({"paths":["α","β"]}),
        ),
        (
            ToolId::GhSearchHistory,
            json!({"issues":["1 - -: x","2 - -: y"]}),
            json!({"issueTitles":["1: x","2: y"]}),
        ),
    ] {
        let mut v = json!({"results":[{"index":0,"data":data},{"index":1,"data":data}],"shared":{"data":{"owner":"org"}}});
        reshape(tool, &mut v);
        assert_eq!(
            v,
            json!({"results":[{"index":0,"data":small},{"index":1,"data":small}],"shared":{"data":{"owner":"org"}}})
        );
    }
}

#[test]
fn compact_repeated_records_share_only_unanimous_labels_and_skip_marginal_headers() {
    let list = json!({"references":vec![json!({"type":"WEB","url":"λ"});8]});
    let mut reply = packet(json!({"advisories":[list]}));
    reshape(ToolId::SecurityCheck, &mut reply);
    let table = &reply["data"]["advisories"][0]["references"];
    assert_eq!(table["shared"], json!({"type":"WEB"}));
    assert_eq!(table["columns"], json!(["url"]));
    assert_eq!(table["rows"], json!(vec![json!(["λ"]); 8]));
    let small = json!({"files":vec![json!({"path":"f","change":"M","patch":"+x"});2]});
    let mut reply = packet(small.clone());
    reshape(ToolId::GhGetHistoryItem, &mut reply);
    assert_eq!(reply["data"], small);
}

#[test]
fn page_repetition_is_scoped_to_the_originating_tool() {
    let hits = (1..32)
        .map(|n| format!("{n}:a long repeated match (col 3)"))
        .collect::<Vec<_>>();
    let label = "a single question that applies to both captured resources";
    let data = json!({
        "files":[{"path":"f","matches":hits}],
        "workflowRuns":["1 date actor success event=pull_request: a","2 date actor success event=pull_request: b","3 date actor success event=pull_request: c"],
        "workflows":{"ci.yml":"ci"},
        "preview":{"selection":{
            "resources":{"first":{"tool":"localFetch"},"second":{"tool":"localFetch"}},
            "captured":{"first":{"question":label,"context":"A","content":{"units":{"a":"X"}}},"second":{"question":label,"context":"B","content":{"units":{"b":"Y"}}}}
        }}
    });
    for tool in ToolId::ALL {
        let mut response = packet(data.clone());
        reshape(tool, &mut response);
        let out = &response["data"];
        let search = matches!(
            tool,
            ToolId::LocalSearch | ToolId::StructureSearch | ToolId::LspSearch
        );
        assert_eq!(
            out["files"][0].get("matchGroups").is_some(),
            search,
            "{tool:?}"
        );
        assert_eq!(
            out.get("event").is_some(),
            tool == ToolId::GhSearchHistory,
            "{tool:?}"
        );
        assert_eq!(
            out["preview"]["selection"].get("shared").is_some(),
            tool == ToolId::Clasify,
            "{tool:?}"
        );
    }
}
