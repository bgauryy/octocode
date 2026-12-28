//! Option validation, error kinds, and ignore rules.

use super::*;

#[test]
fn query_errors_carry_their_kind() {
    let kind = |options: FileSystemQueryOptions| {
        query_file_system(options, &|_, _, _| true, &|| false)
            .expect_err("rejected")
            .kind()
            .clone()
    };
    assert_eq!(
        kind(FileSystemQueryOptions {
            path: ".".to_owned(),
            regex: Some("(".to_owned()),
            ..Default::default()
        }),
        ErrorKind::InvalidPattern
    );
    assert_eq!(
        kind(FileSystemQueryOptions {
            path: ".".to_owned(),
            size_min: Some(6),
            size_max: Some(5),
            ..Default::default()
        }),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        kind(FileSystemQueryOptions {
            path: "/definitely/missing/octocode-root".to_owned(),
            ..Default::default()
        }),
        ErrorKind::NotFound
    );
    for (names, exclude) in [
        (Some(vec!["[.ts".to_owned()]), None),
        (None, Some(vec!["{a,b".to_owned()])),
    ] {
        assert_eq!(
            kind(FileSystemQueryOptions {
                path: ".".to_owned(),
                names,
                exclude,
                ..Default::default()
            }),
            ErrorKind::InvalidGlob
        );
    }
}

/// The walk leaves out what the ignore rules leave out, counts it, and
/// walks it with `includeIgnored`.
#[test]
fn ignore_rules_are_honored_counted_and_lifted() {
    let root = TmpDir::new();
    fs::create_dir_all(root.join(".git")).expect("repository marker");
    fs::create_dir_all(root.join("gen")).expect("gen");
    fs::write(
        root.join(".gitignore"),
        "gen/
*.log
.cache
",
    )
    .expect("gitignore");
    for file in ["a.rs", "b.log", "gen/x.rs", ".cache"] {
        File::create(root.join(file)).expect("file");
    }
    let files = |ignore: IgnorePolicy| {
        let found = query_file_system_inner(FileSystemQueryOptions {
            path: root.to_string_lossy().to_string(),
            entry_type: Some(EntryType::File),
            ignore,
            ..Default::default()
        })
        .expect("query");
        let mut paths = found
            .entries
            .iter()
            .map(|entry| entry.relative_path.replace('\\', "/"))
            .collect::<Vec<_>>();
        paths.sort();
        (paths, found.ignored.len())
    };
    // An ignored dot entry out of view is counted as ignored too: the count
    // is what an empty listing's lead lifts.
    assert_eq!(files(IgnorePolicy::default()), (vec!["a.rs".to_owned()], 3));
    let shown = IgnorePolicy {
        include_ignored: false,
        include_hidden: true,
    };
    assert_eq!(
        files(shown),
        (vec![".gitignore".to_owned(), "a.rs".to_owned()], 3)
    );
    let (all, ignored) = files(IgnorePolicy::ALL);
    assert_eq!(all, [".cache", ".gitignore", "a.rs", "b.log", "gen/x.rs"]);
    assert_eq!(ignored, 0);
}

/// Off Unix there are no mode bits, so these filters are refused; listing every
/// file as if it had filtered is the wrong answer they replaced. `writable`
/// has the read-only attribute.
#[test]
fn a_platform_without_mode_bits_refuses_permission_filters() {
    use super::super::compiled::refuse_unprovable_permissions as refuse;
    let options = |set: fn(&mut FileSystemQueryOptions)| {
        let mut options = FileSystemQueryOptions::default();
        set(&mut options);
        options
    };
    for (query, field) in [
        (
            options(|o| o.permissions = Some("600".to_owned())),
            "permissions",
        ),
        (options(|o| o.executable = Some(true)), "executable"),
        (options(|o| o.readable = Some(true)), "readable"),
    ] {
        let err = refuse(&query, false).expect_err("refused");
        assert!(matches!(err.kind(), ErrorKind::InvalidInput), "{err}");
        assert!(err.to_string().contains(field), "{err}");
        refuse(&query, true).expect("a platform with mode bits answers it");
    }
    refuse(&options(|o| o.writable = Some(true)), false).expect("writable is answerable");
    refuse(&options(|o| o.readable = Some(false)), false).expect("unset is no filter");
}

#[test]
fn rejects_min_depth_greater_than_max_depth() {
    let err = query_file_system_inner(FileSystemQueryOptions {
        path: ".".to_owned(),
        min_depth: Some(2),
        max_depth: Some(1),
        ..Default::default()
    })
    .expect_err("min_depth greater than max_depth must be rejected");

    assert!(err.contains("minDepth must be less than or equal to maxDepth"));
}

/// Entries before `budget_after` are walked as new ones (listed and counted)
/// whatever the clock reads, and the budget starts only past them: a walk that
/// lost an earlier walk's progress redoes it and still moves on.
#[test]
fn entries_before_budget_after_are_listed_and_spend_no_budget() {
    let root = TmpDir::new();
    for name in ["a.ts", "b.ts", "c.ts", "d.ts"] {
        File::create(root.join(name)).expect("file");
    }
    for after in 0..4 {
        let cut = query_file_system_inner(FileSystemQueryOptions {
            path: root.to_string_lossy().to_string(),
            time_budget: Some(std::time::Duration::ZERO),
            budget_after: Some(after),
            ..Default::default()
        })
        .expect("query");
        assert_eq!(cut.walk_position, after, "after {after}");
        assert_eq!(cut.entries.len() as u32, after, "after {after}");
        assert_eq!(cut.total_discovered, after, "after {after}");
        assert_eq!(cut.time_cut.is_some(), after < 4, "after {after}");
    }
}

#[test]
fn iterative_walker_traverses_150_levels_deep_without_recursion_cap_or_skips() {
    let root = TmpDir::new();
    let mut current = root.to_path_buf();
    for depth in 0..150 {
        current = current.join(format!("d{depth}"));
    }
    fs::create_dir_all(&current).expect("create 150-level nested directory");
    let leaf = current.join("deep_leaf.rs");
    fs::write(&leaf, "pub fn deep() {}\n").expect("write deep leaf");

    let found = query_file_system_inner(FileSystemQueryOptions {
        path: root.to_string_lossy().into_owned(),
        entry_type: Some(EntryType::File),
        ..Default::default()
    })
    .expect("150-level walk must succeed");
    assert_eq!(
        found.skipped, 0,
        "no synthetic unreadable skips at depth > 100"
    );
    assert_eq!(found.entries.len(), 1);
    assert!(found.entries[0].relative_path.ends_with("deep_leaf.rs"));
}
