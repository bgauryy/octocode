use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::{Deadline, HOT_TREE_MISS_PARSES, HOT_TREE_SOURCE_BYTE_CAP, parse_with_hot_memo};

fn rust_language() -> tree_sitter::Language {
    tree_sitter_rust::LANGUAGE.into()
}

#[test]
fn hot_trees_reuse_across_bounded_deadlines_and_recompute_on_distinct_source() {
    let language = rust_language();
    let code_a = "pub fn compute_hot_tree_probe_alpha_unique_991(x: usize) -> usize { x + 1 }\n";
    let code_b = "pub fn compute_hot_tree_probe_beta_unique_992(x: usize) -> usize { x + 2 }\n";
    let deadline = Deadline(Some(Instant::now() + Duration::from_secs(30)));

    let before = HOT_TREE_MISS_PARSES.load(Ordering::Relaxed);
    let first = parse_with_hot_memo(None, &language, code_a, deadline).expect("first parse");
    assert_eq!(first.root_node().kind(), "source_file");
    let after_first = HOT_TREE_MISS_PARSES.load(Ordering::Relaxed);
    assert!(after_first > before, "cold parse must invoke tree-sitter");

    let second = parse_with_hot_memo(None, &language, code_a, deadline).expect("cached parse");
    assert_eq!(second.root_node().kind(), "source_file");
    let after_second = HOT_TREE_MISS_PARSES.load(Ordering::Relaxed);
    assert_eq!(
        after_second, after_first,
        "warm parse under bounded deadline must clone from HOT_TREES without re-parsing"
    );

    let third = parse_with_hot_memo(None, &language, code_b, deadline).expect("distinct parse");
    assert_eq!(third.root_node().kind(), "source_file");
    assert!(
        HOT_TREE_MISS_PARSES.load(Ordering::Relaxed) > after_second,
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
    let deadline = Deadline(Some(Instant::now() + Duration::from_secs(30)));

    let before = HOT_TREE_MISS_PARSES.load(Ordering::Relaxed);
    let tree1 = parse_with_hot_memo(None, &language, &huge, deadline).expect("oversized parse 1");
    assert_eq!(tree1.root_node().kind(), "source_file");
    let after_first = HOT_TREE_MISS_PARSES.load(Ordering::Relaxed);
    assert!(after_first > before);

    let tree2 = parse_with_hot_memo(None, &language, &huge, deadline).expect("oversized parse 2");
    assert_eq!(tree2.root_node().kind(), "source_file");
    assert!(
        HOT_TREE_MISS_PARSES.load(Ordering::Relaxed) > after_first,
        "sources larger than HOT_TREE_SOURCE_BYTE_CAP must bypass HOT_TREES"
    );
}
