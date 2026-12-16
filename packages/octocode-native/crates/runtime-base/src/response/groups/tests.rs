//! F2 groups: one grouping and one pricer for every path-only view.
use super::*;

fn entry(dir: &str, item: Value) -> Entry {
    Entry {
        dir: dir.to_owned(),
        item,
    }
}

/// Walk order merges a directory the listing returns to into its group; a
/// rank opens a new group for it, so the rank order stays the answer.
#[test]
fn merged_groups_join_a_directory_and_runs_keep_the_rank() {
    let entries = || {
        vec![
            entry("src", json!("a.rs")),
            entry("src/x", json!("b.rs")),
            entry("src", json!("c.rs")),
        ]
    };
    assert_eq!(
        groups(entries(), Order::Merged),
        json!([{"dir": "src", "files": ["a.rs", "c.rs"]}, {"dir": "src/x", "files": ["b.rs"]}])
            .as_array()
            .expect("groups")
            .clone()
    );
    assert_eq!(
        groups(entries(), Order::Runs),
        json!([
            {"dir": "src", "files": ["a.rs"]},
            {"dir": "src/x", "files": ["b.rs"]},
            {"dir": "src", "files": ["c.rs"]},
        ])
        .as_array()
        .expect("groups")
        .clone()
    );
}

/// An entry costs its item and a comma, plus its group's header when it
/// opens the group; the pricer and the groups agree on what a page holds.
#[test]
fn each_entry_costs_its_item_and_the_header_it_opens() {
    let costs = costs([("src", 6), ("src", 6), ("lib", 6)]);
    let header = header_chars("src");
    assert_eq!(
        costs[0],
        Cost {
            entry: 7,
            header,
            continues: false
        }
    );
    assert_eq!(
        costs[1],
        Cost {
            entry: 7,
            header,
            continues: true
        }
    );
    assert_eq!(costs[2].header, header_chars("lib"));
    assert!(!costs[2].continues);
    // The whole listing, priced, is the groups' length.
    let grouped = groups(
        [
            entry("src", json!("a.rs")),
            entry("src", json!("b.rs")),
            entry("lib", json!("c.rs")),
        ],
        Order::Runs,
    );
    let item = octocode_engine::json_size::utf16_units(&json!("a.rs")).expect("size");
    let priced: usize = super::costs([("src", item), ("src", item), ("lib", item)])
        .iter()
        .map(|cost| cost.entry + if cost.continues { 0 } else { cost.header })
        .sum();
    let shown = octocode_engine::json_size::utf16_units(&grouped).expect("size");
    // The pricer counts a comma after every item and header: one more per
    // group than the groups render inside the list's brackets, so it never
    // prices a page shorter than it renders.
    assert_eq!(priced, shown - 2 + grouped.len() + 1, "{grouped:?}");
}

/// Hoist L-5: rows grouped only where the groups are shorter, so no view
/// grows; every row reads back by `dir + "/" + name` with its own fields.
#[test]
fn rows_are_grouped_only_where_that_is_shorter_and_read_back_whole() {
    let deep = (0..6)
        .map(|n| json!({"path": format!("packages/octocode-native/crates/tool-local/src/f{n}.rs")}))
        .collect::<Vec<_>>();
    let grouped = group_rows(&deep, Order::Merged).expect("shorter grouped");
    assert_eq!(grouped.len(), 1);
    assert_eq!(rows_of(&grouped), deep);
    let counted = (0..4)
        .map(|n| json!({"path": format!("src/deep/dir/f{n}.rs"), "matchCount": n + 1}))
        .collect::<Vec<_>>();
    let grouped = group_rows(&counted, Order::Merged).expect("shorter grouped");
    assert_eq!(
        grouped[0]["files"][1],
        json!({"name": "f1.rs", "matchCount": 2})
    );
    assert_eq!(rows_of(&grouped), counted);
    // Flat paths in distinct directories, or one row, stay flat.
    let flat = [
        json!({"path": "a/x.rs"}),
        json!({"path": "b/y.rs"}),
        json!({"path": "z.rs"}),
    ];
    assert_eq!(group_rows(&flat, Order::Merged), None);
    assert_eq!(group_rows(&deep[..1], Order::Merged), None);
    assert_eq!(
        group_rows(&[json!("not a row"), json!("x")], Order::Merged),
        None
    );
}

/// A directory with one row states it as its own path: a one-entry group
/// (`{"a/b/":["x.rs (1)"]}`) is longer than the row it groups, so it stays a
/// flat row beside the groups, and every row still reads back whole.
#[test]
fn a_directory_with_one_row_stays_a_flat_row() {
    let rows = [
        json!({"path": "src/deep/dir/f0.rs", "matchCount": 1}),
        json!({"path": "src/deep/dir/f1.rs", "matchCount": 2}),
        json!({"path": "src/deep/dir/f2.rs", "matchCount": 3}),
        json!({"path": "lib/only/one.rs", "matchCount": 4}),
        json!({"path": "src/deep/dir/f3.rs", "matchCount": 5}),
    ];
    for order in [Order::Merged, Order::Runs] {
        let grouped = group_rows(&rows, order).expect("shorter grouped");
        let singles = grouped
            .iter()
            .filter(|item| {
                item.get("dir").is_some()
                    && item["files"]
                        .as_array()
                        .is_some_and(|files| files.len() == 1)
            })
            .count();
        assert_eq!(singles, 0, "{order:?}: {grouped:?}");
        assert!(grouped.contains(&rows[3]), "{order:?}: {grouped:?}");
        let mut back = rows_of(&grouped);
        let mut want = rows.to_vec();
        if order == Order::Merged {
            back.sort_by_key(|row| row["matchCount"].as_u64());
            want.sort_by_key(|row| row["matchCount"].as_u64());
        }
        assert_eq!(back, want, "{order:?}");
    }
}

/// A root entry names itself; an absolute path keeps its leading `/`.
#[test]
fn a_path_splits_into_its_directory_and_name_and_back() {
    for path in [
        "README.md",
        "src/lib.rs",
        "/abs/file.rs",
        "/top.rs",
        "a/b/c.d.ts",
    ] {
        let (dir, name) = split(path);
        assert_eq!(path_of(dir, name), path, "{path}");
    }
    assert_eq!(split("README.md"), (".", "README.md"));
}

/// A files or count view's rows state each file as one entry string,
/// `"<path> (<count>[, terms A|B][, lines A|B])"`, a group's entries named
/// in it: one shape for every count view, flat or grouped. A row with a
/// field the string cannot state stays an object; every string reads back.
#[test]
fn count_view_rows_are_entry_strings() {
    let rows = json!([
        {"dir": "src/core", "files": [{"name": "a.rs", "matchCount": 4}, {"name": "b.rs", "matchCount": 2, "termCounts": [1, 1]}]},
        {"path": "src/main.rs", "matchedLines": [3, 9]},
        {"path": "docs/x.md"},
        {"path": "a.rs", "score": 1.5}
    ]);
    let mut data = json!({"files": rows});
    summary_strings(data["files"].as_array_mut().expect("files"));
    assert_eq!(
        data["files"],
        json!([
            {"dir": "src/core", "files": ["a.rs (4)", "b.rs (2, terms 1|1)"]},
            "src/main.rs (lines 3|9)",
            "docs/x.md",
            {"path": "a.rs", "score": 1.5}
        ])
    );
    let read = rows_of_summaries(&data["files"].as_array().expect("files")[..3]);
    assert_eq!(
        read,
        vec![
            json!({"path": "src/core/a.rs", "matchCount": 4}),
            json!({"path": "src/core/b.rs", "matchCount": 2, "termCounts": [1, 1]}),
            json!({"path": "src/main.rs", "matchedLines": [3, 9]}),
            json!({"path": "docs/x.md"}),
        ]
    );
}
