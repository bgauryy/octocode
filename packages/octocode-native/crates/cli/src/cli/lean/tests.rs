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

#[test]
fn source_retains_exact_bytes_coordinates_and_selection() {
    let numbered = (40..90)
        .map(|i| format!("{i}{}\tλ:{i}🦀\r\n", if i == 41 { ':' } else { '-' }))
        .collect::<String>();
    let mut v = packet(json!({"content":numbered}));
    reshape(ToolId::LocalFetch, &mut v);
    let s = &v["data"]["source"];
    assert_eq!(s["startLine"], 40);
    assert_eq!(s["endLine"], 89);
    assert_eq!(s["selectedLines"], json!([41]));
    assert_eq!(
        s["text"],
        (40..90)
            .map(|i| format!("\tλ:{i}🦀\r\n"))
            .collect::<String>()
    );
    for raw in [
        format!("1:a\n{numbered}"),
        format!("39-48:symbol\n{numbered}"),
        format!("[outline]\n{numbered}"),
        format!("{numbered}90:"),
        "1:exact".to_owned(),
    ] {
        let mut v = packet(json!({"content":raw}));
        reshape(ToolId::GhGetFileContent, &mut v);
        assert_eq!(v["data"]["content"], raw);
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
fn restore_only_proven_empty_rows_in_an_exact_window() {
    let numbered = (201..=241)
        .filter(|n| !matches!(n, 206 | 207 | 219))
        .map(|n| format!("{n}:value {n}\n"))
        .collect::<String>();
    let expected = (201..=241)
        .map(|n| {
            if matches!(n, 206 | 207 | 219) {
                "\n".to_owned()
            } else {
                format!("value {n}\n")
            }
        })
        .collect::<String>();
    for tool in [ToolId::LocalFetch, ToolId::GhGetFileContent] {
        let mut page = packet(
            json!({"content":numbered,"pagination":{"unit":"lines","offset":200,"length":41}}),
        );
        reshape(tool, &mut page);
        assert_eq!(page["data"]["source"]["text"], expected);
        assert_eq!(page["data"]["source"]["startLine"], 201);
        assert_eq!(page["data"]["source"]["endLine"], 241);
        let mut plain = packet(json!({"content":numbered}));
        super::reshape(
            tool,
            &mut plain,
            &json!({"queries":[{"path":"p","ranges":[{"startLine":201,"endLine":241}]}]}),
        );
        assert_eq!(plain["data"]["source"]["text"], expected);
        for read in [
            json!({"path":"p","matchString":["value"]}),
            json!({"path":"p","ranges":[{"startLine":201,"endLine":205},{"startLine":208,"endLine":241}]}),
        ] {
            let mut v = packet(
                json!({"content":numbered,"pagination":{"unit":"lines","offset":200,"length":41}}),
            );
            super::reshape(tool, &mut v, &json!({"queries":[read]}));
            assert_eq!(v["data"]["content"], numbered);
        }
        for raw in [
            numbered.replace("208:", "--\n208:"),
            numbered.replace("241:", "240:"),
            numbered.replace("211:", "211-"),
            numbered.replace("241:", "18446744073709551614:"),
            numbered.replace("241:", "242:"),
        ] {
            let mut v = packet(
                json!({"content":raw,"pagination":{"unit":"lines","offset":200,"length":41}}),
            );
            reshape(tool, &mut v);
            assert_eq!(v["data"]["content"], raw);
        }
    }
}

#[test]
fn source_keeps_the_preface_outside_the_coordinate_span() {
    let lines = (1..100).map(|i| format!("{i}:line\n")).collect::<String>();
    for tag in ["[outline]", "[outline: top level]", "[hits]"] {
        let preface = format!("{tag}\n1-99:f\n--\n");
        let mut v = packet(json!({"content":format!("{preface}{lines}")}));
        reshape(ToolId::LocalFetch, &mut v);
        assert_eq!(
            v["data"]["source"],
            json!({"startLine":1,"endLine":99,"preface":preface,"text":"line\n".repeat(99)})
        );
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
fn projection_query_skips_batches_and_does_not_copy_unneeded_fields() {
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
