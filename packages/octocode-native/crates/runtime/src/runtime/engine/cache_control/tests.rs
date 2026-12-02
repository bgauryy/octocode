use super::*;

fn unused_dead_pid() -> u32 {
    (4_000_000_001..4_000_001_000)
        .find(|&pid| {
            pid != std::process::id() && !octocode_runtime_base::process_status::is_alive(pid)
        })
        .expect("unused pid")
}

#[test]
fn clearing_removes_every_store_and_checkpoint_but_keeps_user_outputs_and_live_stages() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let workspace = dir.path().join("work");
    let graph = workspace.join(".octocode/graph");
    let cache_dirs: Vec<_> = octocode_runtime_base::cache::Directory::ALL
        .into_iter()
        .map(|kind| kind.path(&home))
        .chain([
            octocode_tool_github::gh_structure::materialize::materialize_root(&home),
            octocode_tool_clasify::source_capture::url::capture_root(&home),
            home.join("tmp/ratelimit"),
            home.join("tmp/tree"),
            home.join("tmp/tree-staging"),
            graph.join(".facts"),
            octocode_lsp::scip_run::scip_cache_root(&graph),
        ])
        .collect();
    for path in &cache_dirs {
        std::fs::create_dir_all(path).unwrap();
        std::fs::write(path.join("evidence"), "cache").unwrap();
    }

    let dead_pid = unused_dead_pid();
    let live_pid = std::process::id();
    let dead_clone =
        octocode_tool_github::gh_git::stage_root(&home).join(format!("abcd-repo-{dead_pid}-1"));
    let live_clone =
        octocode_tool_github::gh_git::stage_root(&home).join(format!("abcd-repo-{live_pid}-2"));
    let dead_mat_git = home.join(format!("tmp/materialize-git/{dead_pid}-1"));
    let live_mat_git = home.join(format!("tmp/materialize-git/{live_pid}-2"));
    for stage in [&dead_clone, &dead_mat_git] {
        std::fs::create_dir_all(stage).unwrap();
        std::fs::write(stage.join("partial"), "dead").unwrap();
    }
    std::fs::create_dir_all(home.join("tmp/materialize/orphan/empty")).unwrap();

    let kept = [
        home.join("clones/o/r/local-edit"),
        home.join("tmp/clone/o/r/local-edit"),
        home.join("credentials.json"),
        graph.join("published/graph.bin"),
        live_clone.join("user"),
        live_mat_git.join("user"),
    ];
    for path in &kept {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "user").unwrap();
    }

    let removed = clear_disk(&home, &workspace, &graph).unwrap();
    assert_eq!(removed.len(), cache_dirs.len() + 2);
    for path in cache_dirs {
        assert!(!path.exists(), "{}", path.display());
    }
    assert!(!dead_clone.exists());
    assert!(!dead_mat_git.exists());
    assert!(!home.join("tmp/materialize").exists());
    for path in kept {
        assert_eq!(std::fs::read_to_string(path).unwrap(), "user");
    }

    let epoch_1 = octocode_runtime_base::cache::read_cache_epoch(&home);
    assert!(epoch_1 > 0, ".cache-epoch must be written on cache clear");
    assert!(clear_disk(&home, &workspace, &graph).unwrap().is_empty());
    let epoch_2 = octocode_runtime_base::cache::read_cache_epoch(&home);
    assert!(
        epoch_2 > epoch_1,
        ".cache-epoch must strictly advance across consecutive cache clears ({epoch_1} -> {epoch_2})"
    );
}

#[cfg(unix)]
#[test]
fn clearing_refuses_a_symlinked_cache_parent_without_touching_its_target() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(outside.join("response")).unwrap();
    let file = outside.join("response/user");
    std::fs::write(&file, "keep").unwrap();
    std::os::unix::fs::symlink(&outside, home.join("tmp")).unwrap();
    assert!(clear_disk(&home, dir.path(), &dir.path().join(".octocode/graph")).is_err());
    assert_eq!(std::fs::read_to_string(file).unwrap(), "keep");
    assert_eq!(
        octocode_runtime_base::cache::read_cache_epoch(&home),
        0,
        "symlink refusal happens before bumping .cache-epoch"
    );
}
