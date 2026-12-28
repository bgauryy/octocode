use std::time::{Duration, Instant};

use super::{HOT_TREE_SOURCE_BYTE_CAP, hot_tree_miss_parses, parse_tree_cached};

fn rust_language() -> tree_sitter::Language {
    tree_sitter_rust::LANGUAGE.into()
}

#[test]
fn settled_structural_scan_populates_the_same_tree_as_syntax_inspection() {
    use crate::structural::{
        ScanShare, StructuralDemand, StructuralSearchFilesOptions, TreeShare, Walk,
    };
    let dir = octocode_test_support::TmpDir::new();
    let path = dir.join("scope.rs");
    let source = "fn cross_tool_tree_731() { probe(1); }\n";
    std::fs::write(&path, source).expect("source");
    let key = (
        octocode_engine::digest::sha256_digest(source.as_bytes()),
        source.len(),
        super::language_slot(&rust_language()),
    );
    let settled = std::time::SystemTime::now() + octocode_engine::stamp::SourceStamp::SETTLE;
    let options = StructuralSearchFilesOptions {
        path: dir.to_string_lossy().into_owned(),
        pattern: Some("probe($X)".to_owned()),
        rule: None,
        include: None,
        exclude: None,
        default_exclude_dir: None,
        ignore: Default::default(),
        max_depth: None,
        max_files: None,
        skip_files: None,
        max_file_bytes: None,
        global_ignore: Default::default(),
        kept: None,
    };
    let trees = TreeShare::new();
    let scan = octocode_engine::stamp::with_settled_through(Some(settled), || {
        crate::structural::search_files_shared(
            options,
            StructuralDemand::Matches,
            (&|_, _| true, None),
            &|_| "rs".to_owned(),
            &|| false,
            ScanShare {
                walk: Walk::Fresh,
                trees: Some(&trees),
                index_store: None,
            },
        )
        .expect("structural scan")
    });
    assert_eq!(scan.parsed_files, 1);
    assert!(
        super::HOT_TREES.get(&key).is_some(),
        "the next tool can reuse this parse"
    );
    assert_eq!(
        scan.files.first().and_then(|f| f.source_sha256.as_deref()),
        Some(octocode_engine::digest::sha256(source.as_bytes()).as_str())
    );
    let parses = hot_tree_miss_parses();
    parse_tree_cached(source, None, &rust_language(), None, &|| false).expect("inspection");
    assert_eq!(hot_tree_miss_parses(), parses);
    assert!(
        matches!(
            parse_tree_cached(source, None, &rust_language(), None, &|| true),
            Err(super::ParseFailure::Interrupted)
        ),
        "cancellation takes priority even on a hit"
    );
    #[cfg(feature = "tree-sitter-javascript")]
    {
        let js = tree_sitter_javascript::LANGUAGE.into();
        let tree = parse_tree_cached(source, None, &js, None, &|| false).expect("other grammar");
        assert_eq!(tree.root_node().kind(), "program");
    }
}

#[test]
fn hot_trees_reuse_across_bounded_deadlines_and_recompute_on_distinct_source() {
    let language = rust_language();
    let code_a = "pub fn compute_hot_tree_probe_alpha_unique_991(x: usize) -> usize { x + 1 }\n";
    let code_b = "pub fn compute_hot_tree_probe_beta_unique_992(x: usize) -> usize { x + 2 }\n";
    let deadline = Some(Instant::now() + Duration::from_secs(30));

    let before = hot_tree_miss_parses();
    let first =
        parse_tree_cached(code_a, None, &language, deadline, &|| false).expect("first parse");
    assert_eq!(first.root_node().kind(), "source_file");
    let after_first = hot_tree_miss_parses();
    assert!(after_first > before, "cold parse must invoke tree-sitter");

    let second =
        parse_tree_cached(code_a, None, &language, deadline, &|| false).expect("cached parse");
    assert_eq!(second.root_node().kind(), "source_file");
    let after_second = hot_tree_miss_parses();
    assert_eq!(
        after_second, after_first,
        "warm parse under bounded deadline must clone from HOT_TREES without re-parsing"
    );

    let third =
        parse_tree_cached(code_b, None, &language, deadline, &|| false).expect("distinct parse");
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
    let tree1 =
        parse_tree_cached(&huge, None, &language, deadline, &|| false).expect("oversized parse 1");
    assert_eq!(tree1.root_node().kind(), "source_file");
    let after_first = hot_tree_miss_parses();
    assert!(after_first > before);

    let tree2 =
        parse_tree_cached(&huge, None, &language, deadline, &|| false).expect("oversized parse 2");
    assert_eq!(tree2.root_node().kind(), "source_file");
    assert!(
        hot_tree_miss_parses() > after_first,
        "sources larger than HOT_TREE_SOURCE_BYTE_CAP must bypass HOT_TREES"
    );
}

#[cfg(unix)]
#[test]
fn symlink_target_same_size_edit_invalidates_the_cached_tree() {
    let dir = octocode_test_support::TmpDir::new();
    let target = dir.join("target.rs");
    let link = dir.join("link.rs");
    let first = "fn alpha_symlink_v1() { let x = 1; }\n";
    let second = "fn beta_symlink_v2()  { let x = 2; }\n";
    assert_eq!(first.len(), second.len());
    std::fs::write(&target, first).expect("write v1");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    let name = || {
        let source = std::fs::read_to_string(&link).expect("read link");
        let tree =
            parse_tree_cached(&source, None, &rust_language(), None, &|| false).expect("parse");
        let range = tree
            .root_node()
            .named_child(0)
            .expect("function")
            .child_by_field_name("name")
            .expect("name")
            .byte_range();
        source[range].to_owned()
    };
    assert_eq!(name(), "alpha_symlink_v1");
    std::fs::write(&target, second).expect("write v2");
    assert_eq!(name(), "beta_symlink_v2");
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
