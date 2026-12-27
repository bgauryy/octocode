use super::{claim_in_order, lpt_chunk_order, search_files};
use crate::structural::types::{StructuralDemand, StructuralSearchFilesOptions};
use octocode_engine::types::IgnorePolicy;
use octocode_test_support::TmpDir;
use std::sync::OnceLock;

#[test]
fn lpt_chunk_order_schedules_tail_large_ast_file_in_first_wave_with_exact_walk_order() {
    let root = TmpDir::new();
    let tiny_pad = "// comment padding line\n".repeat(41);
    let tiny = format!("{tiny_pad}fn hit_target(v: i32) -> i32 {{ v }}\n");
    assert!(tiny.len() >= 1000 && tiny.len() < 1100);

    let huge_pad = "// large ast padding line\n".repeat(165_000);
    let huge = format!("{huge_pad}fn hit_target(v: i32) -> i32 {{ v + 1 }}\n");
    assert!(huge.len() >= 4 * 1024 * 1024);

    let mut expected_paths = Vec::with_capacity(501);
    let mut candidates = Vec::with_capacity(501);
    for idx in 0..500 {
        let name = format!("f_{idx:03}.rs");
        root.write(&name, &tiny);
        let full = root.join(&name);
        expected_paths.push(full.to_string_lossy().into_owned());
        candidates.push(full);
    }
    let tail_name = "z_tail_huge.rs";
    root.write(tail_name, &huge);
    let tail_full = root.join(tail_name);
    expected_paths.push(tail_full.to_string_lossy().into_owned());
    candidates.push(tail_full);

    let (order, metadata) = lpt_chunk_order(&candidates, &|| false).expect("not stopped");
    // Each candidate's metadata is read once, for the order and for its own
    // evaluation.
    assert_eq!(metadata.len(), candidates.len());
    assert!(metadata.iter().all(Option::is_some));
    assert_eq!(
        metadata[500].as_ref().map(std::fs::Metadata::len),
        Some(huge.len() as u64)
    );
    assert_eq!(order[0], 500);
    assert_eq!(&order[1..], &(0..500).collect::<Vec<_>>()[..]);

    // The claim loop the parallel scan runs, at a worker count of the test's
    // own (not the process-wide cpu share): every candidate is claimed once,
    // in LPT order, so the tail large file is claim 0, the first wave's
    // first. Claim numbers, not thread arrival times, decide it.
    let workers = 4;
    let claims: Vec<OnceLock<usize>> = order.iter().map(|_| OnceLock::new()).collect();
    claim_in_order(workers, &order, |claim, walk_idx| {
        assert!(
            claims[claim].set(walk_idx).is_ok(),
            "claim {claim} handed out twice"
        );
    });
    let claimed: Vec<usize> = claims
        .into_iter()
        .map(|claim| claim.into_inner().expect("every claim made"))
        .collect();
    assert_eq!(claimed, order);
    assert_eq!(claimed[0], candidates.len() - 1, "tail file is claim 0");

    let result = search_files(
        StructuralSearchFilesOptions {
            path: root.path(),
            pattern: Some("fn hit_target($A: i32) -> i32 { $$$ }".to_owned()),
            rule: None,
            include: None,
            default_exclude_dir: None,
            exclude: None,
            ignore: IgnorePolicy::default(),
            max_depth: None,
            max_files: Some(600),
            skip_files: None,
            max_file_bytes: Some(8 * 1024 * 1024),
            global_ignore: Default::default(),
            kept: None,
        },
        StructuralDemand::Matches,
        &|_, _| true,
        &|_| "rs".to_owned(),
        &|| false,
        None,
    )
    .expect("structural search");

    let got_paths: Vec<String> = result.files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(got_paths, expected_paths);
    assert_eq!(result.total_matches, 501);
    assert_eq!(result.parsed_files, 501);
}
