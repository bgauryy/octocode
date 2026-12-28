use super::*;

#[test]
fn tree_depth_is_explicit_and_filters_do_not_implicitly_widen_it() {
    let root = Fixture::new();
    root.write("top.rs", "x");
    root.write("a/mid.rs", "xx");
    root.write("a/b/leaf.rs", "xxx");
    for (depth, expected) in [(1, 1), (2, 2), (3, 3)] {
        let out = run(
            &root.0,
            json!({"operation":"tree","path":root.0,"maxDepth":depth,"extensions":["rs"]}),
        )
        .expect("tree");
        assert_eq!(listed(&out).len(), expected, "{out}");
    }
    let default = run(
        &root.0,
        json!({"operation":"tree","path":root.0,"extensions":["rs"]}),
    )
    .expect("default depth");
    assert_eq!(listed(&default).len(), 1, "{default}");
    let directories = run(
        &root.0,
        json!({"operation":"tree","path":root.0,"maxDepth":3,"entryType":"directory"}),
    )
    .expect("dirs");
    assert!(
        listed(&directories)
            .iter()
            .all(|entry| entry["type"] == "directory"),
        "{directories}"
    );
}

#[test]
fn sort_keys_order_evidence_in_both_directions() {
    let root = Fixture::new();
    for (name, count) in [("a.rs", 3), ("b.rs", 1), ("c.rs", 2)] {
        root.write(name, "x\n".repeat(count));
    }
    for by in ["name", "path", "bytes", "totalLines"] {
        let mut outputs = Vec::new();
        for order in ["asc", "desc"] {
            let query = json!({"operation":"files","path":root.0,"entryType":"file","sort":{"by":by,"order":order}});
            let out = run(&root.0, query.clone()).expect("sorted");
            octocode_runtime_base::test_support::assert_row_contract(
                octocode_runtime_base::id::ToolId::StructureSearch,
                &out,
            );
            let entries = listed(&out);
            if ["bytes", "totalLines"].contains(&by) {
                let key = if by == "bytes" { "size" } else { "totalLines" };
                let values: Vec<u64> = entries
                    .iter()
                    .map(|row| row[key].as_u64().expect("sort value"))
                    .collect();
                assert!(
                    values.windows(2).all(|pair| if order == "asc" {
                        pair[0] <= pair[1]
                    } else {
                        pair[0] >= pair[1]
                    }),
                    "{out}"
                );
            }
            outputs.push(paths(&out));
        }
        outputs[1].reverse();
        assert_eq!(outputs[0], outputs[1], "{by}");
    }
}

/// A folder at the depth limit states how many entries it holds, as
/// ghStructure does (`name/ (n)`), so an empty folder and a full one read
/// apart; a folder the listing opens states none (its entries are listed).
/// What the walk leaves out (a dot entry) is not counted.
#[test]
fn folders_at_the_depth_limit_state_their_entry_count() {
    let root = Fixture::new();
    std::fs::create_dir_all(root.0.join("empty")).expect("empty");
    root.write("full/a.rs", "x");
    root.write("full/b.rs", "x");
    root.write("full/.hidden", "x");
    root.write("full/c/d.rs", "x");
    root.write("top.rs", "x");
    let entries = |out: &Value| -> Vec<String> {
        out["files"]
            .as_array()
            .expect("files")
            .iter()
            .flat_map(|group| match group.as_str() {
                Some(entry) => vec![entry.to_owned()],
                None => group["files"]
                    .as_array()
                    .expect("entries")
                    .iter()
                    .map(|entry| entry.as_str().expect("entry").to_owned())
                    .collect(),
            })
            .collect()
    };
    let one = run(&root.0, json!({"operation":"tree","path":root.0})).expect("tree");
    let shown = entries(&one);
    assert!(shown.contains(&"empty/ (0)".to_owned()), "{one}");
    assert!(shown.contains(&"full/ (3)".to_owned()), "{one}");
    let two = run(
        &root.0,
        json!({"operation":"tree","path":root.0,"maxDepth":2}),
    )
    .expect("tree");
    let shown = entries(&two);
    assert!(shown.contains(&"full/".to_owned()), "{two}");
    assert!(shown.contains(&"c/ (1)".to_owned()), "{two}");
    // Unbounded, every folder is opened: none states a count.
    let all = run(&root.0, json!({"operation":"files","path":root.0})).expect("files");
    assert!(!all["files"].to_string().contains("/ ("), "{all}");
}

/// Folder counts decide ignored entries by the rules a listing of the
/// folder itself would: the root's and its parent's rule files, and its own,
/// listed through the real path or through a link to it alike.
#[test]
fn folder_counts_honor_the_ignore_rules_above_and_inside_each_folder() {
    let root = Fixture::new();
    std::fs::create_dir_all(root.0.join("real/.git")).expect("git dir");
    root.write("real/.gitignore", "*.log\n");
    root.write("real/a/.ignore", "z.txt\n");
    for folder in ["real/a/b", "real/a/c"] {
        for file in ["x.rs", "w.rs", "y.log", "z.txt"] {
            root.write(&format!("{folder}/{file}"), "1");
        }
    }
    root.write("real/a/c/.gitignore", "w.rs\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.0.join("real"), root.0.join("link")).expect("link");
    let listed_roots: &[&str] = if cfg!(unix) {
        &["real", "link"]
    } else {
        &["real"]
    };
    for listed in listed_roots {
        let out = run(
            &root.0,
            json!({"operation":"tree","path":root.0.join(listed),"maxDepth":2}),
        )
        .expect("tree");
        let text = out["files"].to_string();
        assert!(text.contains("b/ (2)"), "{listed}: {out}");
        assert!(text.contains("c/ (1)"), "{listed}: {out}");
    }
}

/// A listing of folders alone read no file's size: its summary states no
/// bytes rather than 0.
#[test]
fn a_summary_without_files_states_no_bytes() {
    let root = Fixture::new();
    root.write("a/x.rs", "xyz");
    root.write("b/y.rs", "xyz");
    let out = run(
        &root.0,
        json!({"operation":"tree","path":root.0,"view":"details"}),
    )
    .expect("tree");
    assert_eq!(out["summary"]["dirCount"], 2, "{out}");
    assert!(out["summary"].get("bytes").is_none(), "{out}");
    let files = run(
        &root.0,
        json!({"operation":"tree","path":root.0,"maxDepth":2,"view":"details"}),
    )
    .expect("tree");
    assert_eq!(files["summary"]["bytes"], 6, "{files}");
}
