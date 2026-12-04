//! Every local page channel, walked generically ([`support::walk`]): each page
//! satisfies the output contract and offers only contract-valid leads, every
//! page lead is followed verbatim, no call repeats, and every row arrives
//! exactly once with the union equal to the fixture's rows.

use crate::support::{self, Workspace};
use octocode_test_support::json_fixture;
use serde_json::Value;

/// Source files of the fixture.
const FILES: usize = 60;

fn fixture(workspace: &Workspace) {
    for index in 0..FILES {
        workspace.write(
            &format!("src/mod{index}.rs"),
            format!("pub fn helper{index}() -> u32 {{\n    {index}\n}}\n\npub fn caller{index}() -> u32 {{\n    helper{index}()\n}}\n"),
        );
    }
}

/// The first result row's data, without its leads.
fn data(output: &Value) -> Value {
    let mut data = crate::support::hit_objects(&output["results"][0]["data"]);
    if let Some(map) = data.as_object_mut() {
        map.remove("next");
        map.remove("related");
    }
    data
}

/// `path:line` of every match of a localSearch page.
fn search_rows(output: &Value) -> Vec<String> {
    data(output)["files"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|file| {
            let path = file["path"].as_str().expect("file path").to_owned();
            file["matches"]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |hit| format!("{path}:{}", hit["line"]))
        })
        .collect()
}

/// The row path of every entry a structureSearch page of `src` lists, named
/// from the row's `path` (the request's, `src`, where it repeats it).
fn listed_rows(output: &Value) -> Vec<String> {
    crate::support::listed_paths(&data(output), "src")
}

#[tokio::test]
async fn local_page_channels_walk_exactly_once() {
    let workspace = Workspace::new();
    fixture(&workspace);
    let runtime = workspace.runtime(&[]);
    type Rows = fn(&Value) -> Vec<String>;
    // What each walk must read: `caller` matches line 5 of every file, and
    // the listing names every file.
    let files = (0..FILES).map(|index| format!("src/mod{index}.rs"));
    let cases: [(&str, Value, Rows, Vec<String>); 2] = [
        (
            "localSearch",
            json_fixture(
                r#"{
                    "queries": [{"path": "src", "matchString": ["caller"]}],
                    "responseChars": 1000
                }"#,
            ),
            search_rows,
            files.clone().map(|file| format!("{file}:5")).collect(),
        ),
        (
            "structureSearch",
            json_fixture(
                r#"{
                    "queries": [{"operation": "files", "path": "src"}],
                    "responseChars": 400
                }"#,
            ),
            listed_rows,
            files.collect(),
        ),
    ];
    for (tool, seed, rows, mut expected) in cases {
        expected.sort();
        let walk = support::walk(&runtime, tool, support::envelope(seed), rows).await;
        assert!(walk.queries.len() >= 3, "{tool} pages: {:?}", walk.queries);
        let mut walked = walk.rows;
        walked.sort();
        assert_eq!(walked, expected, "{tool}");
    }
    runtime.close().await;
}
