//! A stored walk serves its later pages at any window, and is weighed by
//! what it holds.
use super::super::memo;
use super::super::rows::Row;
use super::super::walked::Walked;
use super::*;
use octocode_test_support::json_fixture;
use std::sync::Arc;

fn tree(root: &Fixture) {
    for dir in ["a", "b/deep", "c"] {
        for n in 0..7 {
            root.write(&format!("{dir}/f{n}.rs"), "x\n");
        }
    }
}

fn query(root: &Fixture) -> Value {
    json!({"operation":"files","path":root.0,"entryType":"file","view":"paths"})
}

/// The walk the first page of `query` at `budget` stored, and that page's
/// continuation.
fn stored(root: &Fixture, query: Value, budget: usize) -> (Arc<Walked>, Value) {
    let first = run_budget(&root.0, query, budget).expect("first page");
    let next = first["next"]["nextPage"]["input"]["queries"][0].clone();
    let snapshot = next["snapshot"].as_str().expect("snapshot");
    let (paths, _) = simple_policy(&root.0);
    let walk = memo::get(snapshot, &paths.identity()).expect("stored walk");
    (walk, next)
}

/// One stored walk read at two windows: a page continues at its row offset
/// under whatever window reads it, so a continuation read at another window
/// lists the rows after the ones its page listed, and a walk at either window
/// delivers each row once, in the same order.
#[test]
fn pages_at_two_windows_continue_at_their_row_offset() {
    let root = Fixture::new();
    tree(&root);
    let whole = paths(&run(&root.0, query(&root)).expect("whole"));
    assert_eq!(whole.len(), 21);
    // A window narrower than the listing: its first page continues.
    let first = run_budget(&root.0, query(&root), 150).expect("first page");
    let (_, next) = stored(&root, query(&root), 150);
    let wider = run_budget(&root.0, next, 3_000).expect("a wider window");
    assert!(wider.get("errorCode").is_none(), "{wider}");
    let read = [paths(&first), paths(&wider)].concat();
    assert_eq!(read, whole, "{first} {wider}");
    for budget in [150, 3_000] {
        let pages = walk_pages_budget(&root.0, query(&root), Some(budget));
        let read = pages.iter().flat_map(paths).collect::<Vec<_>>();
        assert_eq!(read, whole, "budget {budget}");
    }
}

/// The weight the memory budget sees covers the rows' own heap: the row
/// table's capacity and each row's strings.
#[test]
fn a_stored_walk_weighs_the_heap_its_rows_hold() {
    let root = Fixture::new();
    tree(&root);
    let (walk, _) = stored(&root, query(&root), 120);
    let strings = |row: &Row| {
        row.dir.capacity()
            + row.entry.capacity()
            + row.display_name.capacity()
            + row.path.capacity()
            + row.name.capacity()
            + row.source.capacity()
    };
    let held = walk.rows.capacity() * std::mem::size_of::<Row>()
        + walk.rows.iter().map(strings).sum::<usize>();
    assert!(
        walk.weight() >= held,
        "weight {} under the rows' {held} bytes",
        walk.weight()
    );
}

/// A paging walk across window edges with a secret-looking path: each row
/// once, in the redacted order, the token on no page, for the default order
/// and a key redaction does not touch.
#[test]
fn a_secret_looking_path_keeps_its_redacted_rank_across_window_edges() {
    let token = format!("ghp_{}", "a1B2c3D4".repeat(5));
    let root = Fixture::new();
    let names = [
        "Z.rs".to_owned(),
        "a.rs".to_owned(),
        format!("{token}.rs"),
        "h.rs".to_owned(),
    ];
    for (size, name) in names.iter().enumerate() {
        root.write(name, "x".repeat(size + 1));
    }
    for sort in [
        json_fixture(r#"{"by": "path", "order": "asc"}"#),
        json_fixture(r#"{"by": "bytes", "order": "desc"}"#),
    ] {
        let query = json!({"operation":"files","path":root.0,"view":"paths","sort":sort});
        let pages = with_window(1, || walk_pages_budget(&root.0, query.clone(), Some(120)));
        assert!(pages.len() >= names.len(), "{pages:?}");
        for page in &pages {
            assert!(!page.to_string().contains(&token), "{page}");
        }
        let read = pages.iter().flat_map(paths).collect::<Vec<_>>();
        let whole = paths(&run(&root.0, query).expect("one window"));
        assert_eq!(read, whole, "{sort}");
        assert_eq!(read.len(), names.len(), "{read:?}");
    }
    let by_path = paths(
        &run(&root.0, json!({"operation":"files","path":root.0,"view":"paths","sort":{"by":"path","order":"asc"}}))
            .expect("listing"),
    );
    let at = |name: &str| by_path.iter().position(|path| path.ends_with(name));
    let redacted = by_path
        .iter()
        .position(|path| {
            !["Z.rs", "a.rs", "h.rs"]
                .iter()
                .any(|name| path.ends_with(name))
        })
        .expect("the redacted row");
    assert!(at("Z.rs") < Some(redacted), "{by_path:?}");
    assert!(
        Some(redacted) < at("a.rs"),
        "ranked by what it reads as: {by_path:?}"
    );
}
