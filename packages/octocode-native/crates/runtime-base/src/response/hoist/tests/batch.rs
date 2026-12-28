//! F4 batch. K4: a batch of graph results on one snapshot states its facts
//! once (moved from `pages/batch` with the stage; unchanged). Shared
//! warnings, shared row fields, hints and merged related calls.
use super::super::batch::keyed;
use super::*;
use octocode_test_support::json_fixture;

/// The group a graph contract declares: a result reads the snapshot its
/// `graph.id` names, and the snapshot's root, creation time, freshness and
/// coverage are facts of that reading.
fn snapshot_group() -> Vec<Keyed> {
    vec![super::keyed_group(
        "/data/graph/id",
        &[
            "/data/graph/root",
            "/data/graph/createdAt",
            "/data/freshness",
            "/data/coverage",
        ],
    )]
}

/// A batch over two snapshots, interleaved: results of one snapshot share
/// its facts, and a result whose call coverage differs (another language)
/// states its own. A failed row reads nothing.
fn batch() -> Vec<Value> {
    let result = |snapshot: &str, language: &str, fresh: bool| {
        json!({"status":"success","data":{
            "graph":{"id":snapshot,"root":format!("{snapshot}/root"),"createdAt":format!("{snapshot}-time")},
            "rows":[{"id":format!("{snapshot}-{language}")}],
            "freshness":{"fresh":fresh,"analysisCurrent":true},
            "coverage":{"language":language,"linkage":{"ratio":0.5}},
        }})
    };
    vec![
        result("a", "typescript", true),
        result("a", "typescript", true),
        result("b", "typescript", true),
        result("a", "rust", true),
        json_fixture(
            r#"{
                "status": "error",
                "data": {"error": "gone", "errorCode": "notFound"}
            }"#,
        ),
        result("a", "rust", true),
        result("b", "typescript", false),
        result("a", "typescript", true),
    ]
}

/// The results as an agent rebuilds them in batch order: a fact a result
/// omits is the one last stated for the reading its `by` names (each item
/// of a `*` list its own reading) in the same repository (the item's
/// `owner` and `repo`, else the row's).
fn rebuilt(results: &[Value], groups: &[Keyed]) -> Vec<Value> {
    let mut whole = results.to_vec();
    for group in groups {
        let mut stated: Vec<(Value, String, Value)> = Vec::new();
        let list = group.by.split_once("/*/").map(|(list, _)| list.to_owned());
        for result in &mut whole {
            let items = match &list {
                Some(list) => (0..result
                    .pointer(list)
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len))
                    .map(|at| format!("{list}/{at}"))
                    .collect(),
                None => vec![String::new()],
            };
            for item in items {
                let at = |pointer: &str| match &list {
                    Some(list) => pointer.replacen(&format!("{list}/*"), &item, 1),
                    None => pointer.to_owned(),
                };
                let Some(read) = result.pointer(&at(&group.by)).cloned() else {
                    continue;
                };
                let held = |key: &str| {
                    result
                        .pointer(&format!("{item}/{key}"))
                        .or_else(|| result.pointer(&format!("/data/{key}")))
                        .cloned()
                };
                let by = json!([held("owner"), held("repo"), read]);
                for pattern in &group.fields {
                    let field = at(pattern);
                    match result.pointer(&field).cloned() {
                        Some(value) => {
                            stated.retain(|(read, name, _)| !(*read == by && name == pattern));
                            stated.push((by.clone(), pattern.clone(), value));
                        }
                        None => {
                            let (parent, key) = field.rsplit_once('/').expect("pointer");
                            if let Some((_, _, value)) = stated
                                .iter()
                                .find(|(read, name, _)| *read == by && name == pattern)
                            {
                                result.pointer_mut(parent).expect("parent")[key] = value.clone();
                            }
                        }
                    }
                }
            }
        }
    }
    whole
}

#[test]
fn a_batch_states_each_snapshot_fact_once_and_rebuilds_whole() {
    let groups = snapshot_group();
    let original = batch();
    let mut results = original.clone();
    keyed(&mut results, &groups);
    assert_eq!(rebuilt(&results, &groups), original, "lossless");
    let group = &groups[0];
    let mut last: Vec<(Value, &str, Value)> = Vec::new();
    let mut omitted = 0;
    for (result, whole) in results.iter().zip(&original) {
        if whole["status"] == "error" {
            assert_eq!(result, whole, "a failed row is left whole");
            continue;
        }
        // Every result still names what it read.
        let by = result.pointer(&group.by).cloned().expect("by stays");
        for field in &group.fields {
            let earlier = last
                .iter()
                .position(|(read, name, _)| *read == by && *name == field.as_str());
            match (result.pointer(field), earlier) {
                (Some(value), Some(at)) => {
                    assert_ne!(*value, last[at].2, "{field} restated: {result}");
                    last[at].2 = value.clone();
                }
                (Some(value), None) => last.push((by.clone(), field, value.clone())),
                (None, Some(_)) => omitted += 1,
                (None, None) => panic!("the first result of a snapshot omits {field}: {result}"),
            }
        }
    }
    assert!(omitted > 0, "a later result omits a repeated fact");
}

/// A batch of one result, or of results that read different snapshots,
/// repeats nothing and is left as it is.
#[test]
fn results_that_share_no_snapshot_stay_whole() {
    let groups = snapshot_group();
    let original = batch();
    let distinct = [&original[0], &original[2]].map(Clone::clone).to_vec();
    let mut results = distinct.clone();
    keyed(&mut results, &groups);
    assert_eq!(results, distinct);
    let mut one = vec![original[0].clone()];
    keyed(&mut one, &groups);
    assert_eq!(one, vec![original[0].clone()]);
}

/// An item read (one pull request in `pullRequests`): a `*` names each
/// item, which is its own reading, keyed within its repository. A summary
/// and a section result of one pull request state its header once; the same
/// number in another repository, or a value that differs, is stated again;
/// every result keeps the number and `headCommitSha`.
#[test]
fn an_item_header_is_stated_once_per_item_and_repository() {
    let groups = vec![super::keyed_group(
        "/data/pullRequests/*/number",
        &[
            "/data/pullRequests/*/state",
            "/data/pullRequests/*/baseCommitSha",
            "/data/pullRequests/*/mergedAt",
        ],
    )];
    let pr = |repo: &str, number: u64, merged: bool, files: bool| {
        let mut item = json!({"number": number, "state": if merged {"merged"} else {"open"},
            "headCommitSha": format!("{repo}-head"), "baseCommitSha": format!("{repo}-base")});
        if merged {
            item["mergedAt"] = json!("2024-01-01T00:00:00Z");
        }
        if files {
            item["files"] = json!(["M +1 -1 a.rs"]);
        }
        json!({"status": "success", "data": {"owner": "o", "repo": repo, "pullRequests": [item]}})
    };
    let original = vec![
        pr("r", 5, true, false),
        pr("r", 5, true, true),
        // The same number in another repository: another item; this one
        // has no `mergedAt` of its own, and no reader may borrow r#5's.
        pr("s", 5, false, true),
        pr("s", 5, false, false),
    ];
    let mut results = original.clone();
    keyed(&mut results, &groups);
    assert_eq!(rebuilt(&results, &groups), original, "lossless");
    let item = |at: usize| &results[at]["data"]["pullRequests"][0];
    for at in 0..results.len() {
        assert_eq!(item(at)["number"], 5, "{results:?}");
        assert!(item(at)["headCommitSha"].is_string(), "{results:?}");
    }
    for key in ["state", "baseCommitSha", "mergedAt"] {
        assert!(item(1).get(key).is_none(), "r#5 restates {key}");
    }
    assert_eq!(item(2)["state"], "open", "s#5 states its own state");
    assert_eq!(item(2)["baseCommitSha"], "s-base");
    assert!(item(3).get("state").is_none(), "{results:?}");
}

/// A securityCheck batch on one repository (three rows of lodash) states its
/// Scorecard once: a later row whose `scoredAt` an earlier one shares omits
/// each Scorecard fact equal to the one last stated, keeps `scoredAt`, and a
/// row whose Scorecard differs, or that holds none, is never given another's.
#[test]
fn a_security_batch_states_an_equal_scorecard_once() {
    let groups: Vec<Keyed> = plan::of(ToolId::SecurityCheck)
        .batch
        .keyed
        .iter()
        .map(|group| {
            super::keyed_group(
                &group.by,
                &group.fields.iter().map(String::as_str).collect::<Vec<_>>(),
            )
        })
        .collect();
    assert!(
        groups
            .iter()
            .any(|group| group.by == "/data/scorecard/scoredAt"),
        "securityCheck declares its Scorecard group: {groups:?}"
    );
    let card = |checks: Value| json!({"score": 7.5, "scoredAt": "2026-08-24", "checks": checks});
    let same = json!({"Code-Review": 7, "SAST": 9});
    let original = vec![
        json!({"index":0,"data":{"advisoryCount":2,"scorecard":card(same.clone())}}),
        json!({"index":1,"data":{"advisoryCount":2,"scorecard":card(same.clone())}}),
        json!({"index":2,"data":{"advisoryCount":3,"scorecard":card(json!({"Code-Review": 3}))}}),
        json!({"index":3,"data":{"advisoryCount":0}}),
        json!({"index":4,"data":{"advisoryCount":1,"scorecard":card(same)}}),
    ];
    let mut results = original.clone();
    keyed(&mut results, &groups);
    let scorecard = |at: usize| &results[at]["data"]["scorecard"];
    assert_eq!(
        scorecard(0),
        &original[0]["data"]["scorecard"],
        "first states all"
    );
    for fact in ["score", "checks"] {
        assert!(
            scorecard(1).get(fact).is_none(),
            "an equal repeat omits {fact}"
        );
    }
    // The last stated checks are row 2's: row 4 states its own again, while
    // its score still equals the last stated.
    assert_eq!(
        scorecard(4)["checks"],
        original[4]["data"]["scorecard"]["checks"]
    );
    assert!(scorecard(4).get("score").is_none());
    assert_eq!(
        scorecard(1)["scoredAt"],
        "2026-08-24",
        "by stays on every row"
    );
    assert_eq!(
        scorecard(2)["checks"],
        json!({"Code-Review": 3}),
        "a differing one is stated"
    );
    assert!(
        scorecard(2).get("score").is_none(),
        "its equal score is not"
    );
    assert!(
        results[3]["data"].get("scorecard").is_none(),
        "no Scorecard is never given one"
    );
    // Nothing is lost: the rows rebuild exactly, each fact stated once.
    assert_eq!(rebuilt(&results, &groups), original);
    let text = Value::Array(results).to_string();
    assert_eq!(text.matches("\"Code-Review\":7").count(), 2, "{text}");
}

/// Every tool's declared groups read from the embedded contract, and a
/// contract without any leaves its batches whole.
#[test]
fn every_tool_reads_its_declared_groups() {
    for tool in ToolId::ALL {
        for group in &plan::of(tool).batch.keyed {
            assert!(group.by.starts_with("/data/"), "{tool:?}: {group:?}");
            assert!(
                group.fields.iter().all(|field| field.starts_with("/data/")),
                "{tool:?}: {group:?}"
            );
        }
    }
}

fn row(index: usize, status: Option<&str>, data: Value) -> Value {
    let mut row = json!({"index": index, "data": data});
    if let Some(status) = status {
        row["status"] = json!(status);
    }
    row
}

fn batch_plan(shared: &[&str], hints: bool, related: bool) -> Plan {
    super::plan(
        Vec::new(),
        Vec::new(),
        Batch {
            keyed: Vec::new(),
            shared: shared
                .iter()
                .map(|pointer| Pattern::parse(pointer))
                .collect(),
            hints,
            related,
        },
    )
}

/// A warning every row states is said once for the call; a warning some
/// rows lack stays on the rows that state it; one row repeats nothing.
#[test]
fn a_warning_every_row_states_is_said_once_for_the_call() {
    let original = json!({"results": [
        row(0, None, json!({"warnings": ["rate limited until 12:00", "row 0 only"]})),
        row(1, None, json!({"warnings": ["rate limited until 12:00"]})),
    ]});
    let mut stated = original.clone();
    super::super::batch::warnings(&mut stated);
    assert_eq!(stated["warnings"], json!(["rate limited until 12:00"]));
    assert_eq!(
        stated["results"][0]["data"]["warnings"],
        json!(["row 0 only"])
    );
    assert!(stated["results"][1]["data"].get("warnings").is_none());
    let one = json!({"results": [row(0, None, json!({"warnings": ["w"]}))]});
    let mut alone = one.clone();
    super::super::batch::warnings(&mut alone);
    assert_eq!(alone, one);
}

/// Hoist G-H4 and C-5: the `commitSha` and `lsp` block every row states
/// alike are stated once in the envelope's `shared.data`, and each row reads
/// them back from there. A value one row lacks or states otherwise stays on
/// every row.
#[test]
fn identity_and_disclosure_every_row_states_alike_are_shared_once() {
    let plan = batch_plan(&["/commitSha", "/lsp"], false, false);
    let lsp = json!({"serverAvailable": true, "level": "semantic"});
    let original = json!({"results": [
        row(0, None, json!({"commitSha": "fdf7", "lsp": lsp, "files": [{"path": "a.rs"}]})),
        row(1, None, json!({"commitSha": "fdf7", "lsp": lsp, "files": [{"path": "b.rs"}]})),
        row(2, None, json!({"commitSha": "fdf7", "lsp": lsp, "files": [{"path": "c.rs"}]})),
    ]});
    let stated = super::hoisted(&plan, &original, &super::optional);
    assert_eq!(
        stated["shared"],
        json!({"data": {"commitSha": "fdf7", "lsp": lsp}})
    );
    for result in stated["results"].as_array().expect("rows") {
        assert!(result["data"].get("commitSha").is_none(), "{stated}");
        assert!(result["data"].get("lsp").is_none(), "{stated}");
    }
    super::assert_recovers(&plan, &original, &stated);
    let mut mixed = original.clone();
    mixed["results"][2]["data"]["commitSha"] = json!("0a1b");
    mixed["results"][1]["data"]
        .as_object_mut()
        .expect("data")
        .shift_remove("lsp");
    assert_eq!(super::hoisted(&plan, &mixed, &super::optional), mixed);
}

/// B4: the sentences every failed row of a batch ends its error with are
/// guidance of the call, said once in the envelope's `hints`; each row keeps
/// the sentences that are its own, and joining a row's error to the moved
/// text gives back the error it was built with. Rows that share no ending,
/// one failed row, or a row that ends alike but mid-sentence move nothing.
#[test]
fn guidance_every_failed_row_ends_its_error_with_is_said_once() {
    let guidance = "Use a path inside the workspace. Also readable: ~/other.";
    let error = |path: &str| format!("Path '{path}' is outside allowed directories. {guidance}");
    let failed = |index: usize, error: String| {
        row(
            index,
            Some("error"),
            json!({"error": error, "errorCode": "outsideAllowedRoots", "hints": ["Set the root."]}),
        )
    };
    let paths = ["/etc/hosts", "/etc/passwd", "/a. B/c"];
    let mut rows = paths
        .iter()
        .enumerate()
        .map(|(index, path)| failed(index, error(path)))
        .collect::<Vec<_>>();
    rows.push(row(3, None, json!({"files": ["a"]})));
    let sent = json!({"results": rows});
    let stated = super::hoisted(&batch_plan(&[], true, false), &sent, &super::optional);
    assert_eq!(
        stated["hints"],
        json!([guidance, "Set the root."]),
        "{stated}"
    );
    for (index, path) in paths.iter().enumerate() {
        let own = stated["results"][index]["data"]["error"]
            .as_str()
            .expect("error");
        assert_eq!(format!("{own} {guidance}"), error(path));
    }
    assert_eq!(stated["results"][3], sent["results"][3]);
    for unshared in [
        vec![failed(0, error("/a"))],
        vec![
            failed(0, error("/a")),
            failed(1, "Path '/b' does not exist.".to_owned()),
        ],
        vec![
            failed(0, "No such ref: main".to_owned()),
            failed(1, "No such ref: not main".to_owned()),
        ],
        vec![
            failed(0, error("/a")),
            row(1, Some("error"), json!({"errorCode": "notFound"})),
        ],
    ] {
        let sent = json!({"results": unshared});
        let stated = super::hoisted(&batch_plan(&[], true, false), &sent, &super::optional);
        for (row, built) in stated["results"]
            .as_array()
            .into_iter()
            .flatten()
            .zip(sent["results"].as_array().into_iter().flatten())
        {
            assert_eq!(row["data"].get("error"), built["data"].get("error"));
        }
    }
}

/// Hoist M03 and L-B: the hints every empty or failed row states alike go
/// to the envelope's `hints`; a row with evidence keeps none of them moved,
/// and a hint one empty row lacks stays where it is.
#[test]
fn hints_every_empty_or_failed_row_states_are_said_once() {
    let plan = batch_plan(&[], true, false);
    let original = json!({"results": [
        row(0, Some("empty"), json!({"files": [], "hints": ["Widen the scope.", "Try matchString as a regex."]})),
        row(1, None, json!({"files": [{"path": "a.rs"}]})),
        row(2, Some("empty"), json!({"files": [], "hints": ["Widen the scope.", "Try matchString as a regex."]})),
        row(3, Some("error"), json!({"error": "e", "errorCode": "pathNotFound", "hints": ["Widen the scope.", "Check the path."]})),
    ]});
    let stated = super::hoisted(&plan, &original, &super::optional);
    assert_eq!(stated["hints"], json!(["Widen the scope."]), "{stated}");
    assert_eq!(
        stated["results"][0]["data"]["hints"],
        json!(["Try matchString as a regex."])
    );
    assert_eq!(
        stated["results"][3]["data"]["hints"],
        json!(["Check the path."])
    );
    let one = json!({"results": [row(0, Some("empty"), json!({"hints": ["h"]}))]});
    assert_eq!(super::hoisted(&plan, &one, &super::optional), one);
}

/// Hoist K-3: single-query `related` calls of one tool from two or more
/// rows become one envelope call holding each row's query in row order, as
/// many per call as the tool takes; every query runs as its row's would.
#[test]
fn single_query_related_calls_of_one_tool_merge_into_one_envelope_call() {
    let plan = batch_plan(&[], false, true);
    let check = |name: &str| json!({"kind": "related", "tool": "securityCheck", "input": {"queries": [{"name": name, "ecosystem": "npm"}]}});
    let other = json!({"kind": "related", "tool": "ghSearchRepo", "input": {"queries": [{"keywords": ["x"]}]}});
    let original = json!({"results": [
        row(0, None, json!({"artifacts": [], "related": [check("lodash"), other.clone()]})),
        row(1, None, json!({"artifacts": [], "related": [check("axios")]})),
        row(2, None, json!({"artifacts": [], "related": [check("lodash")]})),
    ]});
    let stated = super::hoisted(&plan, &original, &super::optional);
    let merged = &stated["related"];
    let per_call = crate::response::result::rows_per_call(ToolId::SecurityCheck);
    let queries = merged
        .as_array()
        .expect("envelope related")
        .iter()
        .inspect(|call| {
            assert_eq!(call["tool"], "securityCheck");
            assert!(call["input"]["queries"].as_array().expect("queries").len() <= per_call);
        })
        .flat_map(|call| {
            call["input"]["queries"]
                .as_array()
                .expect("queries")
                .clone()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        queries,
        [
            json!({"name": "lodash", "ecosystem": "npm"}),
            json!({"name": "axios", "ecosystem": "npm"})
        ]
    );
    assert_eq!(
        stated["results"][0]["data"]["related"],
        json!([other]),
        "{stated}"
    );
    assert!(
        stated["results"][1]["data"].get("related").is_none(),
        "{stated}"
    );
    // One row's calls, or calls of different tools, stay on their rows.
    let lone = json!({"results": [
        row(0, None, json!({"artifacts": [], "related": [check("lodash")]})),
        row(1, None, json!({"artifacts": [], "related": [other]})),
    ]});
    assert_eq!(super::hoisted(&plan, &lone, &super::optional), lone);
}

/// A failed or empty row keeps its own `related` calls (its recovery, which
/// its hints name) beside it when its recovery differs from the other such
/// rows'; rows with evidence still merge theirs as before, and failed rows
/// offering the same recovery state it once.
#[test]
fn a_failed_or_empty_row_keeps_its_own_related_calls() {
    let plan = batch_plan(&[], false, true);
    let listing = |path: &str| json!({"kind": "related", "tool": "ghStructure", "input": {"queries": [{"operation": "tree", "owner": "o", "repo": "r", "path": path}]}});
    let original = json!({"results": [
        row(0, None, json!({"files": [{"path": "a"}], "related": [listing("a")]})),
        row(1, Some("error"), json!({"error": "e", "errorCode": "pathNotFound", "related": [listing("src")]})),
        row(2, Some("empty"), json!({"files": [], "related": [listing("lib")]})),
        row(3, None, json!({"files": [{"path": "b"}], "related": [listing("b")]})),
        row(4, Some("error"), json!({"error": "e", "errorCode": "pathNotFound", "related": [listing("docs")]})),
    ]});
    let stated = super::hoisted(&plan, &original, &super::optional);
    for (at, path) in [(1, "src"), (2, "lib"), (4, "docs")] {
        assert_eq!(
            stated["results"][at]["data"]["related"],
            json!([listing(path)]),
            "row {at}: {stated}"
        );
    }
    let merged = stated["related"].as_array().expect("envelope related");
    assert_eq!(merged.len(), 1, "{stated}");
    assert_eq!(
        merged[0]["input"]["queries"],
        json!([
            listing("a")["input"]["queries"][0],
            listing("b")["input"]["queries"][0]
        ]),
        "{stated}"
    );
    for at in [0, 3] {
        assert!(
            stated["results"][at]["data"].get("related").is_none(),
            "row {at}: {stated}"
        );
    }
    super::assert_recovers(&plan, &original, &stated);
    // Rows with evidence alone hoist as they did: the batch above less its
    // empty and failed rows merges the same calls the same way.
    let evidence = json!({"results": [
        row(0, None, json!({"files": [{"path": "a"}], "related": [listing("a")]})),
        row(1, None, json!({"files": [{"path": "b"}], "related": [listing("b")]})),
    ]});
    let alone = super::hoisted(&plan, &evidence, &super::optional);
    assert_eq!(alone["related"], stated["related"], "{alone}");
    // Failed rows that all offer the same recovery: stated once, for all.
    let failed = |index: usize| {
        row(
            index,
            Some("error"),
            json!({"error": "e", "errorCode": "notFound", "related": [listing("src")]}),
        )
    };
    let same = json!({"results": [failed(0), failed(1)]});
    let once = super::hoisted(&plan, &same, &super::optional);
    assert_eq!(once["related"], json!([listing("src")]), "{once}");
    for at in [0, 1] {
        assert!(
            once["results"][at]["data"].get("related").is_none(),
            "row {at}: {once}"
        );
    }
}

/// GR4: two empty matches on one file offer the same outline and history
/// reads but different text searches. Their recoveries differ as wholes, so
/// neither moves: each row's `related[]` keeps the order its hint names,
/// and every hint naming "related[] in order" still sits beside the whole
/// list it describes.
#[test]
fn a_recovery_row_keeps_the_related_order_its_hint_names() {
    let plan = batch_plan(&[], false, true);
    let call = |tool: &str, query: Value| json!({"kind": "related", "tool": tool, "input": {"queries": [query]}});
    let symbols = call(
        "ghGetFileContent",
        json!({"owner": "o", "repo": "r", "path": "command.go", "view": "symbols"}),
    );
    let commits = call(
        "ghSearchHistory",
        json!({"operation": "commit", "owner": "o", "repo": "r", "path": "command.go"}),
    );
    let miss = |index: usize, literal: &str| {
        let related = json!([
            symbols.clone(),
            call(
                "ghSearchCode",
                json!({"owner": "o", "repo": "r", "keywords": [literal]})
            ),
            commits.clone(),
        ]);
        row(
            index,
            Some("empty"),
            json!({
                "hints": ["related[] in order: this file's declarations, the text in other files, the commits that changed it."],
                "related": related,
            }),
        )
    };
    let original = json!({"results": [miss(0, "func Execute"), miss(1, "func Run")]});
    let stated = super::hoisted(&plan, &original, &super::optional);
    for at in [0, 1] {
        assert_eq!(
            stated["results"][at]["data"]["related"], original["results"][at]["data"]["related"],
            "row {at}: {stated}"
        );
    }
    assert!(stated.get("related").is_none(), "{stated}");
    // The invariant on every row: a hint naming the order sits beside a
    // whole list in that order (its first call reads the file's outline).
    for result in stated["results"].as_array().expect("rows") {
        let names_order = result["data"]["hints"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|hint| {
                hint.as_str()
                    .is_some_and(|hint| hint.contains("related[] in order"))
            });
        if names_order {
            assert_eq!(result["data"]["related"][0], symbols, "{result}");
            assert_eq!(
                result["data"]["related"].as_array().map(Vec::len),
                Some(3),
                "{result}"
            );
        }
    }
    super::assert_recovers(&plan, &original, &stated);
    // The same whole recovery on every row moves once, for all: the
    // envelope holds that one list in the order the hint names, whether or
    // not the hints move too.
    let same = json!({"results": [miss(0, "func Execute"), miss(1, "func Execute")]});
    for hints in [false, true] {
        let once = super::hoisted(&batch_plan(&[], hints, true), &same, &super::optional);
        for at in [0, 1] {
            assert!(
                once["results"][at]["data"].get("related").is_none(),
                "{once}"
            );
        }
        assert_eq!(
            once["related"], same["results"][0]["data"]["related"],
            "{once}"
        );
    }
}

/// VC2's merge case on the embedded contract (K-3): each artifactSearch row
/// offers one single-query securityCheck call for its resolved package; the
/// batch states one envelope call holding the three queries in row order,
/// and no row keeps its own.
#[test]
fn an_artifact_batch_offers_one_security_check_for_its_packages() {
    let check = |ecosystem: &str, name: &str, version: &str| {
        json!({"kind": "related", "tool": "securityCheck", "input": {"queries": [
            {"operation": "package", "ecosystem": ecosystem, "packageName": name, "version": version}]}})
    };
    let packages = [
        ("npm", "zod", "3.25.76"),
        ("npm", "express", "5.1.0"),
        ("npm", "chalk", "5.4.1"),
    ];
    let mut envelope = json!({"results": packages
        .iter()
        .enumerate()
        .map(|(index, (ecosystem, name, version))| row(index, None, json!({
            "artifacts": [{"name": name, "version": version}],
            "related": [check(ecosystem, name, version)],
        })))
        .collect::<Vec<_>>()});
    apply(ToolId::ArtifactSearch, &mut envelope);
    let merged = envelope["related"].as_array().expect("envelope related");
    assert_eq!(merged.len(), 1, "{envelope}");
    assert_eq!(merged[0]["tool"], "securityCheck");
    assert_eq!(
        merged[0]["input"]["queries"],
        json!(packages
            .iter()
            .map(|(ecosystem, name, version)| json!({
                "operation": "package", "ecosystem": ecosystem, "packageName": name, "version": version}))
            .collect::<Vec<_>>())
    );
    for result in envelope["results"].as_array().expect("rows") {
        assert!(result["data"].get("related").is_none(), "{envelope}");
    }
}

#[test]
fn independent_empty_matches_share_recovery_without_losing_their_files() {
    let plan = batch_plan(&[], true, true);
    let search = json!({"tool":"ghSearchCode","input":{"queries":[{"owner":"o","repo":"r","matchString":["missing"]}]}});
    let empty = |index, path: &str| {
        row(
            index,
            Some("empty"),
            json!({"totalLines":index+1,"related":[
                {"tool":"ghGetFileContent","input":{"queries":[{"owner":"o","repo":"r","view":"symbols","path":path}]}}, search
            ]}),
        )
    };
    let mut original = json!({"results":[empty(0,"a.ts"),empty(1,"b.ts"),empty(2,"a.ts")]});
    let stated = super::hoisted(&plan, &original, &super::optional);
    assert_eq!(stated["related"][1], search, "{stated}");
    assert_eq!(
        stated["related"][0]["input"]["queries"],
        json!([
            original["results"][0]["data"]["related"][0]["input"]["queries"][0],
            original["results"][1]["data"]["related"][0]["input"]["queries"][0]
        ])
    );
    for (at, result) in stated["results"].as_array().unwrap().iter().enumerate() {
        assert_eq!(result["data"]["totalLines"], at + 1);
        assert!(result["data"].get("related").is_none());
    }
    // A hint may already have moved to the envelope before related calls are processed.
    for result in original["results"].as_array_mut().unwrap() {
        result["data"]["hints"] = json!(["First inspect the file's outline."]);
    }
    let guided = super::hoisted(&plan, &original, &super::optional);
    assert!(guided.get("related").is_none());
    assert_eq!(
        guided["results"][1]["data"]["related"],
        original["results"][1]["data"]["related"]
    );
}
