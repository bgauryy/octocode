use std::time::{Duration, Instant};

use super::{HOT_TREE_SOURCE_BYTE_CAP, hot_tree_miss_parses, parse_with_hot_memo};

fn rust_language() -> tree_sitter::Language {
    tree_sitter_rust::LANGUAGE.into()
}

#[test]
fn hot_trees_reuse_across_bounded_deadlines_and_recompute_on_distinct_source() {
    let language = rust_language();
    let code_a = "pub fn compute_hot_tree_probe_alpha_unique_991(x: usize) -> usize { x + 1 }\n";
    let code_b = "pub fn compute_hot_tree_probe_beta_unique_992(x: usize) -> usize { x + 2 }\n";
    let deadline = Some(Instant::now() + Duration::from_secs(30));

    let before = hot_tree_miss_parses();
    let first = parse_with_hot_memo(None, &language, code_a, deadline).expect("first parse");
    assert_eq!(first.root_node().kind(), "source_file");
    let after_first = hot_tree_miss_parses();
    assert!(after_first > before, "cold parse must invoke tree-sitter");

    let second = parse_with_hot_memo(None, &language, code_a, deadline).expect("cached parse");
    assert_eq!(second.root_node().kind(), "source_file");
    let after_second = hot_tree_miss_parses();
    assert_eq!(
        after_second, after_first,
        "warm parse under bounded deadline must clone from HOT_TREES without re-parsing"
    );

    let third = parse_with_hot_memo(None, &language, code_b, deadline).expect("distinct parse");
    assert_eq!(third.root_node().kind(), "source_file");
    assert!(
        hot_tree_miss_parses() > after_second,
        "distinct source must parse freshly"
    );
}

#[test]
fn oversized_sources_above_cap_do_not_populate_hot_trees() {
    let language = rust_language();
    let mut huge = String::with_capacity(HOT_TREE_SOURCE_BYTE_CAP + 1024);
    while huge.len() <= HOT_TREE_SOURCE_BYTE_CAP {
        huge.push_str("fn padding_line_oversized_guard_unique_993() {}\n");
    }
    let deadline = Some(Instant::now() + Duration::from_secs(30));

    let before = hot_tree_miss_parses();
    let tree1 = parse_with_hot_memo(None, &language, &huge, deadline).expect("oversized parse 1");
    assert_eq!(tree1.root_node().kind(), "source_file");
    let after_first = hot_tree_miss_parses();
    assert!(after_first > before);

    let tree2 = parse_with_hot_memo(None, &language, &huge, deadline).expect("oversized parse 2");
    assert_eq!(tree2.root_node().kind(), "source_file");
    assert!(
        hot_tree_miss_parses() > after_first,
        "sources larger than HOT_TREE_SOURCE_BYTE_CAP must bypass HOT_TREES"
    );
}

#[cfg(unix)]
#[test]
fn stamped_hot_trees_ignore_symlinks_and_do_not_serve_stale_trees() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("target.rs");
    let link = dir.path().join("link.rs");
    let code_v1 = "fn alpha_symlink_v1() { let x = 1; }\n";
    let code_v2 = "fn brava_symlink_v2() { let x = 2; }\n";
    assert_eq!(code_v1.len(), code_v2.len());
    std::fs::write(&target, code_v1).expect("write v1");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");

    // Force settled clock so regular files would be eligible.
    let settled_future = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    octocode_engine::stamp::with_settled_through(Some(settled_future), || {
        assert!(
            super::settled_regular_stamp(&target).is_some(),
            "regular settled file should produce a stamp"
        );
        assert!(
            super::settled_regular_stamp(&link).is_none(),
            "symlink must NOT produce a STAMPED_HOT_TREES stamp"
        );

        let language = rust_language();
        let deadline = Some(Instant::now() + Duration::from_secs(30));
        let tree_v1 = parse_with_hot_memo(
            super::settled_regular_stamp(&link).map(|s| (link.as_path(), s)),
            &language,
            code_v1,
            deadline,
        )
        .expect("parse v1");
        std::fs::write(&target, code_v2).expect("write v2");
        let tree_v2 = parse_with_hot_memo(
            super::settled_regular_stamp(&link).map(|s| (link.as_path(), s)),
            &language,
            code_v2,
            deadline,
        )
        .expect("parse v2");

        let name_v1 = &code_v1[tree_v1
            .root_node()
            .named_child(0)
            .unwrap()
            .child_by_field_name("name")
            .unwrap()
            .byte_range()];
        let name_v2 = &code_v2[tree_v2
            .root_node()
            .named_child(0)
            .unwrap()
            .child_by_field_name("name")
            .unwrap()
            .byte_range()];
        assert_eq!(name_v1, "alpha_symlink_v1");
        assert_eq!(name_v2, "brava_symlink_v2");
    });
}

#[test]
fn tree_cache_mode_bypass_and_lookup_only_do_not_populate_hot_trees() {
    use super::{HOT_TREES, TreeCacheMode, language_slot, parse_tree_cached_with};

    let language = rust_language();
    let slot = language_slot(&language);
    let stop = || false;

    let bypass_src = "pub fn bypass_cache_probe_unique_771() -> usize { 1 }\n";
    let bypass_digest = octocode_engine::digest::sha256_digest(bypass_src.as_bytes());
    let tree = parse_tree_cached_with(
        bypass_src,
        Some(bypass_digest),
        None,
        &language,
        None,
        &stop,
        TreeCacheMode::Bypass,
    )
    .expect("bypass parse");
    assert_eq!(tree.root_node().kind(), "source_file");
    assert!(
        HOT_TREES
            .get(&(bypass_digest, bypass_src.len(), slot))
            .is_none(),
        "TreeCacheMode::Bypass must not insert into HOT_TREES"
    );

    let lookup_src = "pub fn lookup_only_probe_unique_772() -> usize { 2 }\n";
    let lookup_digest = octocode_engine::digest::sha256_digest(lookup_src.as_bytes());
    let tree = parse_tree_cached_with(
        lookup_src,
        Some(lookup_digest),
        None,
        &language,
        None,
        &stop,
        TreeCacheMode::LookupOnly,
    )
    .expect("lookup-only cold parse");
    assert_eq!(tree.root_node().kind(), "source_file");
    assert!(
        HOT_TREES
            .get(&(lookup_digest, lookup_src.len(), slot))
            .is_none(),
        "TreeCacheMode::LookupOnly must not insert on miss"
    );

    // Populating inserts, and subsequent LookupOnly hits cleanly.
    let _ = parse_tree_cached_with(
        lookup_src,
        Some(lookup_digest),
        Some(512),
        &language,
        None,
        &stop,
        TreeCacheMode::Populate,
    )
    .expect("populate parse");
    assert!(
        HOT_TREES
            .get(&(lookup_digest, lookup_src.len(), slot))
            .is_some(),
        "TreeCacheMode::Populate must retain in HOT_TREES"
    );
    let reused = parse_tree_cached_with(
        lookup_src,
        Some(lookup_digest),
        None,
        &language,
        None,
        &stop,
        TreeCacheMode::LookupOnly,
    )
    .expect("lookup-only warm parse");
    assert_eq!(reused.root_node().kind(), "source_file");
}
