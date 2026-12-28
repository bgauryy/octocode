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
    octocode_engine::stamp::settle_written_so_far();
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
        row.dir.capacity() + row.path.capacity() + row.name.capacity() + row.source.capacity()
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

/// A walk keeps each row's fields, not its text: only the rows a page may
/// list get their entry text built, however many rows the walk holds.
#[test]
fn a_page_builds_entry_text_for_its_own_rows_only() {
    let root = Fixture::new();
    let files = 600;
    for at in 0..files {
        root.write(&format!("f{at:04}.rs"), "x");
    }
    for view in ["paths", "details"] {
        let before = super::super::rows::entry_texts_built();
        let out = run(
            &root.0,
            json!({"operation":"files","path":root.0,"view":view,"limit":20}),
        )
        .expect("listing");
        let shown = listed(&out).len();
        assert!(shown < files, "{out}");
        let built = super::super::rows::entry_texts_built() - before;
        assert!(
            built < files,
            "{view}: {built} texts for {shown} listed rows"
        );
    }
}

/// A page builds each row's text once: the text that prices a row for the
/// window is the one the page lists, in a paths view and in a details view
/// that reads no detail of its own (a line rank already counted the lines).
/// So it is whatever times the rows state: all in one second (the page
/// states it once), every row another, or one second up to a row and
/// another after it, near the page's end or past it.
#[test]
fn a_page_builds_each_row_text_once() {
    const FILES: usize = 600;
    let root = Fixture::new();
    let paths: Vec<_> = (0..FILES)
        .map(|at| root.write(&format!("f{at:04}.rs"), "x\n"))
        .collect();
    // Whole seconds long settled, and the moment the files were written,
    // not yet settled (its rows may or may not share a second).
    let settled = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let at_second = move |second: u64| settled + std::time::Duration::from_secs(second);
    let written = std::time::SystemTime::now();
    // Each layout's name, and the time it gives the row at each place.
    type Layout = (String, Box<dyn Fn(usize) -> std::time::SystemTime>);
    let mut times: Vec<Layout> = vec![
        ("just written".into(), Box::new(move |_| written)),
        ("one second".into(), Box::new(move |_| at_second(0))),
        (
            "a second each".into(),
            Box::new(move |at| at_second(u64::from(at % 2 == 1))),
        ),
    ];
    // Rows rank by name here (one line each): a second that changes at row
    // `split`, around and past where a page of the shared time ends.
    for split in [1, 100, 300, 400, 450, 500, 527, 528, 550, 599] {
        times.push((
            format!("another second from row {split}"),
            Box::new(move |at| at_second(u64::from(at >= split))),
        ));
    }
    for (times, time_of) in &times {
        for (at, path) in paths.iter().enumerate() {
            std::fs::File::options()
                .write(true)
                .open(path)
                .and_then(|file| file.set_modified(time_of(at)))
                .expect("dated");
        }
        for (view, sort) in [
            ("paths", json!({"by":"path","order":"asc"})),
            ("paths", json!({"by":"modifiedAt","order":"asc"})),
            ("details", json!({"by":"totalLines","order":"desc"})),
        ] {
            let before = super::super::rows::entry_texts_built();
            let out = run(
                &root.0,
                json!({"operation":"files","path":root.0,"view":view,"sort":sort}),
            )
            .expect("listing");
            let built = super::super::rows::entry_texts_built() - before;
            // The rows a page may list are those it shows and the one after,
            // which tells the fit the next does not fit.
            let rows = listed(&out);
            let shown = rows.len();
            assert!(
                built <= shown + 1,
                "{times}, {view} by {sort}: {built} texts for {shown} listed rows"
            );
            // A time the page states once is every listed entry's.
            if let Some(time) = out["modifiedAt"].as_str() {
                let files = out["files"].to_string();
                assert!(
                    !files.contains("Z)"),
                    "{times}: an entry states its own time beside {time}: {out}"
                );
            }
        }
    }
}
