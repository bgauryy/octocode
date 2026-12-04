use super::*;

#[test]
fn response_budgets_preserve_every_path_and_source_metadata_once() {
    let root = Fixture::new();
    for dir in ["a", "b/deep", "c"] {
        for n in 0..7 {
            root.write(&format!("{dir}/f{n}.rs"), "x\n".repeat(n + 1));
        }
    }
    for operation in ["tree", "files"] {
        let row = json!({"operation":operation,"view":"details","path":root.0,"maxDepth":4,"entryType":"file"});
        let whole = run(&root.0, row.clone()).expect("whole");
        let mut expected = listed(&whole);
        expected.sort_by_key(|entry| entry["path"].as_str().expect("path").to_owned());
        assert_eq!(expected.len(), 21);
        for budget in [1, 250, 700] {
            let pages = walk_pages_budget(&root.0, row.clone(), Some(budget));
            assert!(pages.len() > 1);
            let mut actual: Vec<Value> = pages.iter().flat_map(listed).collect();
            actual.sort_by_key(|entry| entry["path"].as_str().expect("path").to_owned());
            assert_eq!(actual, expected, "{operation}, budget {budget}");
            for page in &pages {
                assert!(page["pagination"].get("pageSize").is_none(), "{page}");
                assert!(
                    page.get("calls").is_none(),
                    "private call bundle leaked: {page}"
                );
            }
        }
    }
}

#[test]
fn a_private_page_past_end_is_explicitly_out_of_range() {
    let root = Fixture::new();
    root.write("a.rs", "a\n");
    let out = run(
        &root.0,
        json!({"operation":"tree","path":root.0,"rowOffset":999}),
    )
    .expect("private page");
    assert_eq!(out["pagination"]["outOfRange"], true, "{out}");
    assert!(listed(&out).is_empty(), "{out}");
}

/// A window cut by the walk's time budget says where the walk stopped once,
/// on the page that resumes the walk: earlier pages of the window
/// only mark the row partial (`walkDeadline`). All continue with `nextPage`.
#[test]
fn a_time_cut_window_states_the_cut_once_on_the_page_that_resumes_the_walk() {
    use super::super::cut::{Cut, TimeWindow};
    for (offset, end) in [(0, 10), (10, 20), (20, 30)] {
        let cut = Cut {
            offset,
            end,
            total: 30,
            requested: 1000,
            available: 30,
            limit_cut: false,
            time_cut: Some("b.rs".to_owned()),
            time_window: TimeWindow::Whole,
            walk_position: 40,
            walk_offset: 0,
            early_exit: false,
            total_discovered: 30,
            scan_offset: 0,
            covered: 30,
            snapshot: "a".repeat(64),
            pins_through: None,
        };
        let mut out = json!({});
        let mut warnings = Vec::new();
        cut.finish(&mut out, &files_query(), &mut warnings);
        let out = octocode_runtime_base::response::result::finished(out);
        let last = end == 30;
        let stated = warnings
            .iter()
            .filter(|w| w.contains("time budget"))
            .count();
        assert_eq!(
            stated,
            usize::from(last),
            "rows {offset}..{end}: {warnings:?}"
        );
        let next = &out["next"]["nextPage"]["input"]["queries"][0];
        assert_eq!(next.get("walkOffset").is_some(), last, "{out}");
        assert_eq!(next.get("snapshot").is_some(), !last, "{out}");
        assert!(
            out["partialReasons"]
                .as_array()
                .is_some_and(|reasons| reasons.contains(&json!("walkDeadline"))),
            "rows {offset}..{end}: {out}"
        );
        assert!(out.get("terminalLimit").is_none(), "{out}");
    }
}
