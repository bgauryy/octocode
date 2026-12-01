use super::{lpt_chunk_order, search_files};
use crate::structural::types::{StructuralDemand, StructuralSearchFilesOptions};
use octocode_engine::types::IgnorePolicy;
use octocode_test_support::TmpDir;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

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
    candidates.push(tail_full.clone());

    let order = lpt_chunk_order(&candidates);
    assert_eq!(order[0], 500);
    assert_eq!(&order[1..], &(0..500).collect::<Vec<_>>()[..]);

    let seen_in_compile = Mutex::new(HashSet::<PathBuf>::new());
    let started = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
    let recorded = Arc::clone(&started);

    let workers = octocode_engine::cpu::host().share().max(1);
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
            judge: None,
            global_ignore: Default::default(),
            kept: None,
        },
        StructuralDemand::Matches,
        &|_, _| true,
        &|path| {
            if !seen_in_compile
                .lock()
                .expect("seen")
                .insert(path.to_path_buf())
            {
                recorded.lock().expect("started").push(path.to_path_buf());
            }
            "rs".to_owned()
        },
        &|| false,
        None,
    )
    .expect("structural search");

    if workers > 1 {
        let launch_order = started.lock().expect("started");
        let tail_rank = launch_order
            .iter()
            .position(|path| path == &tail_full)
            .expect("tail file evaluated");
        assert!(
            tail_rank < workers,
            "4 MiB tail AST file must launch in wave 1 (< {workers}), launched at rank {tail_rank}"
        );
    }

    let got_paths: Vec<String> = result.files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(got_paths, expected_paths);
    assert_eq!(result.total_matches, 501);
    assert_eq!(result.parsed_files, 501);
}
