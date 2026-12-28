use super::*;

fn pause() {
    std::thread::sleep(std::time::Duration::from_millis(30));
}

fn names(out: &Value) -> Vec<String> {
    let mut names = listed(out)
        .iter()
        .map(|entry| entry["path"].as_str().expect("path").to_owned())
        .collect::<Vec<_>>();
    names.sort();
    names
}

/// A repeated first page answers the same, snapshot included, for a tree and
/// a files listing.
#[test]
fn a_repeated_first_page_answers_the_same() {
    let root = Fixture::new();
    root.write("a/one.rs", "x\n");
    root.write("b/two.rs", "x\n");
    for operation in ["tree", "files"] {
        let row = json!({"operation":operation,"path":root.0,"maxDepth":3});
        let first = run(&root.0, row.clone()).expect("first");
        let again = run(&root.0, row).expect("again");
        assert_eq!(first, again, "{operation}");
    }
}

/// An entry created or removed in the listed root, or in a folder at the
/// depth limit whose count the row states, shows on the next first page.
#[test]
fn a_changed_directory_shows_on_the_next_first_page() {
    let root = Fixture::new();
    root.write("top.rs", "x\n");
    root.write("deep/one.rs", "x\n");
    let row = json!({"operation":"tree","path":root.0,"maxDepth":1});
    let count = |out: &Value| {
        listed(out)
            .iter()
            .find(|entry| entry["path"].as_str().is_some_and(|p| p.ends_with("deep")))
            .map(ToString::to_string)
            .expect("deep folder")
    };
    let before = run(&root.0, row.clone()).expect("before");
    assert!(count(&before).contains('1'), "{before}");
    pause();
    root.write("deep/two.rs", "x\n");
    let grown = run(&root.0, row.clone()).expect("grown");
    assert!(count(&grown).contains('2'), "{grown}");
    pause();
    std::fs::remove_file(root.0.join("deep/two.rs")).expect("remove");
    std::fs::remove_file(root.0.join("deep/one.rs")).expect("remove");
    let shrunk = run(&root.0, row.clone()).expect("shrunk");
    assert!(count(&shrunk).contains('0'), "{shrunk}");
    let files = json!({"operation":"files","path":root.0,"maxDepth":2});
    let listing = run(&root.0, files.clone()).expect("listing");
    pause();
    root.write("new.rs", "x\n");
    let after = run(&root.0, files.clone()).expect("after");
    assert_eq!(names(&after).len(), names(&listing).len() + 1, "{after}");
    pause();
    std::fs::remove_file(root.0.join("new.rs")).expect("remove");
    let back = run(&root.0, files).expect("back");
    assert_eq!(names(&back), names(&listing));
}

/// A listing cut at a small `limit` is never what a larger `limit` reads.
#[test]
fn a_cut_listing_is_not_reused_for_a_larger_limit() {
    let root = Fixture::new();
    for n in 0..10 {
        root.write(&format!("f{n}.rs"), "x\n");
    }
    let small = run(
        &root.0,
        json!({"operation":"files","path":root.0,"limit":2}),
    )
    .expect("small");
    assert_eq!(names(&small).len(), 2, "{small}");
    for limit in [10, 20] {
        let larger = run(
            &root.0,
            json!({"operation":"files","path":root.0,"limit":limit}),
        )
        .expect("larger");
        assert_eq!(names(&larger).len(), 10, "limit {limit}: {larger}");
    }
    let unlimited = run(&root.0, json!({"operation":"files","path":root.0})).expect("unlimited");
    assert_eq!(names(&unlimited).len(), 10, "{unlimited}");
}

#[test]
fn cache_bypass_neither_serves_nor_seeds_a_repeated_first_page() {
    use super::super::listing::listing_walks;
    use octocode_io::memo::with_cache_bypass;

    let root = Fixture::new();
    root.write("one.rs", "x\n");
    octocode_engine::stamp::settle_written_so_far();
    let read = || run(&root.0, json!({"operation": "files", "path": root.0})).expect("files");
    let first = with_cache_bypass(true, read);
    let before = listing_walks();
    assert_eq!(read(), first);
    assert!(listing_walks() > before, "bypass primed a fresh listing");

    let warm = listing_walks();
    assert_eq!(read(), first);
    assert_eq!(listing_walks(), warm, "enabled repeat missed");
    assert_eq!(with_cache_bypass(true, read), first);
    assert!(listing_walks() > warm, "bypass reused a listing");
}

/// Two clients can share a worker and workspace under different home policies.
/// Each should walk only once, even when the two listings happen to agree.
#[test]
fn repeated_first_page_survives_an_interleaved_policy() {
    use super::super::listing::listing_walks;
    let root = Fixture::new();
    root.write("one.rs", "x\n");
    octocode_engine::stamp::settle_written_so_far();
    let (a, security) = simple_policy(&root.0);
    let b = simple_policy(&root.0).0.closing(&root.0.join("other-home"));
    let read = |policy: &PathPolicy| {
        execute_row(
            json!({"operation": "files", "path": root.0}),
            policy,
            &security,
            &NeverCancel,
        )
        .expect("files")
    };
    let start = listing_walks();
    let first = read(&a);
    assert_eq!(read(&b), first);
    let warm = listing_walks();
    assert_eq!(warm - start, 2, "one cold walk per policy");
    assert_eq!(read(&a), first);
    assert_eq!(read(&b), first);
    assert_eq!(listing_walks() - warm, 0, "one policy displaced the other");
}
