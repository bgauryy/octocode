//! The file views (`paths`, `countMatches`) name each directory once per
//! group of its files where that is shorter than every full path, as
//! localSearch's file views do: every file stays listed once, with its count.
use super::*;
use octocode_runtime_base::id::ToolId;
use serde_json::Value;

const FOLDER: &str = "deeply/nested/source/folder";

/// Six files of one deep folder, file `i` holding `i + 1` hits, and one at
/// the root holding one.
fn fixture() -> Fixture {
    let root = Fixture::new();
    for index in 0..6 {
        root.write(
            &format!("{FOLDER}/f{index}.ts"),
            "hit(1);\n".repeat(index + 1),
        );
    }
    root.write("top.ts", "hit(0);\n");
    root
}

/// A page as the response delivers it: published, then stated once
/// (entry strings, folder groups).
fn delivered(out: &Value) -> Value {
    let mut published =
        octocode_runtime_base::test_support::published(ToolId::StructureSearch, out);
    if let Some(data) = published["results"][0]["data"].as_object_mut() {
        octocode_runtime_base::response::hoist::apply_on(ToolId::StructureSearch, data);
    }
    published
}

fn view(root: &Fixture, view: &str, by: Option<&str>) -> Value {
    let mut row = json!({"operation":"match","rule":{"pattern":"hit($A)"},"path":root.0,"parser":"typescript","view":view});
    if let Some(by) = by {
        row["sort"] = json!({"by": by});
    }
    row
}

/// The folders a published `files` list states: each group's key, and the
/// folder of each flat entry.
fn stated_folders(files: &Value) -> Vec<String> {
    files
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| match item {
            Value::Object(group) => group.keys().next().expect("a folder key").clone(),
            entry => {
                let path = entry.as_str().expect("an entry string");
                let path = octocode_runtime_base::response::groups::entry_name(path);
                format!(
                    "{}/",
                    octocode_runtime_base::response::groups::split(path).0
                )
            }
        })
        .collect()
}

#[test]
fn a_file_view_states_each_folder_once_and_every_file_with_its_count() {
    let root = fixture();
    for (name, by) in [
        ("paths", None),
        ("countMatches", None),
        ("countMatches", Some("matchCount")),
    ] {
        let out = run(&root.0, view(&root, name, by)).expect("file view");
        let delivered = delivered(&out);
        let files = &delivered["results"][0]["data"]["files"];
        // Every file once, with the count the scan found in it.
        let mut listed = file_view_rows(files);
        listed.sort();
        let mut expected = (0..6)
            .map(|index| (format!("{FOLDER}/f{index}.ts"), index + 1))
            .chain([("top.ts".to_owned(), 1)])
            .map(|(path, count)| (path, (name == "countMatches").then_some(count)))
            .collect::<Vec<_>>();
        expected.sort();
        assert_eq!(listed, expected, "{name} {by:?}: {files}");
        // No folder is stated twice: its files share one group.
        let folders = stated_folders(files);
        let mut once = folders.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), folders.len(), "{name} {by:?}: {files}");
    }
}

/// Pages cut as they publish (grouped where shorter): walking every page of
/// a narrow window lists each file once, and no page restates a folder
/// another entry of it states.
#[test]
fn walking_a_grouped_file_view_lists_every_file_once() {
    let root = fixture();
    for window in [120, 200, 400] {
        let mut row = view(&root, "countMatches", None);
        let mut seen = Vec::new();
        let mut pages = 0;
        loop {
            pages += 1;
            assert!(pages < 20, "window {window}: the walk ends");
            let out = run_window(&root.0, row.clone(), window).expect("page");
            let delivered = delivered(&out);
            let files = &delivered["results"][0]["data"]["files"];
            let folders = stated_folders(files);
            let mut once = folders.clone();
            once.sort();
            once.dedup();
            assert_eq!(once.len(), folders.len(), "window {window}: {files}");
            seen.extend(file_view_rows(files));
            match out["next"].get("nextPage") {
                Some(next) => row = next["input"].clone(),
                None => break,
            }
        }
        seen.sort();
        let paths = seen
            .iter()
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>();
        let mut unique = paths.clone();
        unique.dedup();
        assert_eq!(paths, unique, "window {window}: each file once");
        assert_eq!(paths.len(), 7, "window {window}: every file");
    }
}
