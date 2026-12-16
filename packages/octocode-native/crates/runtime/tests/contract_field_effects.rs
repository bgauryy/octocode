//! Common fields must change observable behavior consistently across tools.
use crate::support::{Workspace, call, row_data};
use octocode_test_support::json_fixture;
use serde_json::json;

#[tokio::test]
async fn matching_and_context_have_the_same_meaning_in_search_and_reads() {
    let workspace = Workspace::new();
    let path = workspace.write(
        "source.txt",
        "before\nNeedle\nafter\nseparator\nneedle\ntail\n",
    );
    let runtime = workspace.runtime(&[]);
    for (mode, expected) in [("sensitive", vec![5]), ("insensitive", vec![2, 5])] {
        for tool in ["localSearch", "localFetch"] {
            let query = if tool == "localSearch" {
                let case = if mode == "sensitive" { "-s" } else { "-i" };
                json!({"rgCommand": format!("rg -F {case} -B 1 needle '{}'", path.display())})
            } else {
                json!({"path":path,"matchString":["needle"],"caseMode":mode,"regexEngine":"literal","contextLines":{"before":1,"after":0}})
            };
            let result = call(&runtime, tool, query).await.expect("query executes");
            let data = &crate::support::hit_objects(row_data(&result));
            let content = if tool == "localFetch" {
                data["content"].as_str().expect("source").to_owned()
            } else {
                data["files"][0]["matches"]
                    .as_array()
                    .expect("matches")
                    .iter()
                    .map(|hit| hit["value"].as_str().expect("value"))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let numbered = content
                .lines()
                .filter_map(octocode_runtime_base::response::numbered::numbered_row)
                .map(|row| (row.line, row.text))
                .collect::<std::collections::BTreeMap<_, _>>();
            let wanted = expected
                .iter()
                .flat_map(|line| [line - 1, *line])
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(
                numbered
                    .keys()
                    .copied()
                    .collect::<std::collections::BTreeSet<_>>(),
                wanted,
                "{tool} {mode}: {data}"
            );
            for hit in &expected {
                assert_eq!(numbered[hit].to_lowercase(), "needle");
            }
        }
    }
    runtime.close().await;
}

#[tokio::test]
async fn shared_walk_filters_select_the_same_files_in_text_structure_and_ast() {
    let workspace = Workspace::new();
    for path in [
        "src/keep.rs",
        "src/drop.rs",
        "test/keep.rs",
        "src/nested/keep.rs",
    ] {
        workspace.write(path, "pub fn needle() {}\n");
    }
    let runtime = workspace.runtime(&[]);
    for (tool, mut query) in [
        (
            "localSearch",
            json!({"rgCommand": format!(
                "rg -l -F -i -g 'src/**/*.rs' -g '!**/drop.rs' -g '!src/nested/**' needle '{}'",
                workspace.workspace.display()
            )}),
        ),
        (
            "structureSearch",
            json_fixture(r#"{"operation": "files", "entryType": "file"}"#),
        ),
        (
            "structureSearch",
            json_fixture(
                r#"{
                    "operation": "match",
                    "parser": "rust",
                    "rule": {"pattern": "pub fn needle() {}"},
                    "view": "paths"
                }"#,
            ),
        ),
    ] {
        if tool != "localSearch" {
            query["path"] = json!(workspace.workspace);
            query["include"] = json_fixture(r#"["src/**/*.rs"]"#);
            query["exclude"] = json_fixture(r#"["**/drop.rs", "src/nested/**"]"#);
        }
        let result = call(&runtime, tool, query).await.expect("filtered walk");
        let data = row_data(&result);
        let paths = if tool == "structureSearch" {
            // A listing names its entries as row paths.
            crate::support::listed_paths(data)
        } else {
            data["files"]
                .as_array()
                .expect("files")
                .iter()
                .flat_map(|row| {
                    // A files view's entry string: its path, then its fields.
                    if let Some(entry) = row.as_str() {
                        vec![octocode_runtime_base::response::groups::entry_name(entry).to_owned()]
                    } else if let Some(path) = row["path"].as_str() {
                        vec![path.to_owned()]
                    } else {
                        // A folder group: each entry's path is folder + name.
                        octocode_runtime_base::response::groups::rows_of_summaries(
                            std::slice::from_ref(row),
                        )
                        .iter()
                        .map(|entry| entry["path"].as_str().expect("entry path").to_owned())
                        .collect()
                    }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(paths, ["src/keep.rs"], "{tool}: {data}");
    }
    runtime.close().await;
}
