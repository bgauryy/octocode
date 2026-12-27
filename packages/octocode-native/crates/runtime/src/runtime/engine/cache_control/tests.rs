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

    let cleared = clear_disk(&home, &workspace, &graph).unwrap();
    assert!(cleared.in_use.is_empty());
    assert_eq!(cleared.removed.len(), cache_dirs.len() + 2);
    let facts = graph.join(".facts");
    for path in cache_dirs.iter().filter(|path| **path != facts) {
        assert!(!path.exists(), "{}", path.display());
    }
    // The folder a build opens its lock in may stay; nothing in it does.
    for folder in [facts.join("jobs"), facts.clone()] {
        let left = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().path())
            .filter(|path| *path != facts.join("jobs"))
            .collect::<Vec<_>>();
        assert_eq!(left, Vec::<PathBuf>::new());
    }
    assert!(!dead_clone.exists());
    assert!(!dead_mat_git.exists());
    assert!(!home.join("tmp/materialize").exists());
    for path in kept {
        assert_eq!(std::fs::read_to_string(path).unwrap(), "user");
    }

    let epoch_1 = octocode_runtime_base::cache::read_cache_epoch(&home);
    assert!(epoch_1 > 0, ".cache-epoch must be written on cache clear");
    let again = clear_disk(&home, &workspace, &graph).unwrap();
    assert!(again.removed.is_empty() && again.in_use.is_empty());
    let epoch_2 = octocode_runtime_base::cache::read_cache_epoch(&home);
    assert!(
        epoch_2 > epoch_1,
        ".cache-epoch must strictly advance across consecutive cache clears ({epoch_1} -> {epoch_2})"
    );
}

/// A running build holds its job's lock: the clear leaves that job whole and
/// says so, and takes every other one.
#[test]
fn clearing_keeps_and_reports_the_graph_job_a_build_holds() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let graph = dir.path().join("graph");
    let jobs = graph.join(".facts/jobs");
    let [held_job, free_job] = ["held", "free"].map(|name| jobs.join(name));
    for job in [&held_job, &free_job] {
        std::fs::create_dir_all(job).unwrap();
        std::fs::write(job.join("a.fact"), "facts").unwrap();
    }
    let lock = octocode_io::lock::open_lock_file(&held_job.with_extension("lock")).unwrap();
    let octocode_io::lock::TryLock::Locked(lock) = octocode_io::lock::try_lock(lock).unwrap()
    else {
        panic!("nobody else holds the job");
    };

    let cleared = clear_disk(&home, dir.path(), &graph).unwrap();
    assert_eq!(cleared.in_use, std::slice::from_ref(&held_job));
    assert!(cleared.removed.contains(&free_job));
    assert!(!free_job.exists());
    assert_eq!(
        std::fs::read_to_string(held_job.join("a.fact")).unwrap(),
        "facts"
    );

    // Both replies say how many jobs keep the clear incomplete.
    let reply = |cleared: ClearedDisk| CacheClearResult {
        removed: cleared.removed,
        in_use: cleared.in_use,
        restart_mcp: true,
    };
    let partial = reply(cleared);
    assert!(partial.summary().contains("not complete: 1 graph"));
    let json = serde_json::to_value(&partial).unwrap();
    assert_eq!(json["inUse"], serde_json::json!([held_job]));

    drop(lock);
    let cleared = clear_disk(&home, dir.path(), &graph).unwrap();
    assert!(cleared.in_use.is_empty());
    assert_eq!(cleared.removed, std::slice::from_ref(&held_job));
    assert!(!held_job.exists());
    assert!(!reply(cleared).summary().contains("not complete"));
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

#[test]
fn clearing_removes_lsp_workspaces_and_rustup_which_cache() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let workspace = dir.path().join("work");
    let graph = workspace.join(".octocode/graph");
    let lsp_ws = home.join("lsp-workspaces");
    let rustup_which = home.join("lsp").join("rustup-which.json");
    std::fs::create_dir_all(&lsp_ws).unwrap();
    std::fs::write(lsp_ws.join("ws.json"), "{}").unwrap();
    std::fs::create_dir_all(rustup_which.parent().unwrap()).unwrap();
    std::fs::write(&rustup_which, r#"{"path":"/usr/bin/rust-analyzer"}"#).unwrap();

    let cleared = clear_disk(&home, &workspace, &graph).unwrap();
    assert!(!lsp_ws.exists(), "lsp-workspaces must be removed");
    assert!(
        !rustup_which.exists(),
        "lsp/rustup-which.json must be removed"
    );
    assert!(cleared.removed.contains(&lsp_ws));
    assert!(cleared.removed.contains(&rustup_which));
}
