use super::*;

fn scratch_dir() -> tempfile::TempDir {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-git-tests");
    std::fs::create_dir_all(&base).expect("create .octocode/tmp/tiny-git-tests");
    tempfile::TempDir::new_in(base).expect("tempdir")
}

fn git_ok(dir: &Path, args: &[&str]) {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args(args);
    let out = run_command_bounded(cmd, None, LOCAL_GIT_TIMEOUT).expect("git run");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn create_edit_isolation_cow_ports_and_remove_round_trip() {
    let scratch = scratch_dir();
    let home = scratch.path().join("home");
    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(&repo).expect("repo dir");
    git_ok(&repo, &["init"]);
    git_ok(&repo, &["config", "user.email", "test@example.com"]);
    git_ok(&repo, &["config", "user.name", "Test"]);
    std::fs::write(repo.join("src.txt"), "main-v1\n").expect("write src");
    std::fs::create_dir_all(repo.join("node_modules/pkg")).expect("node_modules");
    std::fs::write(
        repo.join("node_modules/pkg/index.js"),
        "module.exports = 1;\n",
    )
    .expect("write pkg");
    git_ok(&repo, &["add", "src.txt"]);
    git_ok(&repo, &["commit", "-m", "initial"]);

    let sb0 = AgentSandbox::create(&home, &repo, Some("agent-a")).expect("create sb0");
    assert_eq!(sb0.id, "agent-a");
    assert_eq!(sb0.slot, 0);
    assert_eq!(sb0.port_base, 10_100);
    assert!(sb0.worktree_path.join("src.txt").is_file());
    assert!(sb0.cargo_target_dir.is_dir());
    assert!(!sb0.cow_cloned.iter().any(|name| name == "target"));

    let sb1 = AgentSandbox::create(&home, &repo, Some("agent-b")).expect("create sb1");
    assert_eq!(sb1.slot, 1);
    assert_eq!(sb1.port_base, 10_200);

    // Mutating the sandbox worktree never touches the primary working tree!
    std::fs::write(sb0.worktree_path.join("src.txt"), "sandbox-mutated\n").expect("mutate sandbox");
    assert_eq!(
        std::fs::read_to_string(repo.join("src.txt")).expect("read main"),
        "main-v1\n"
    );

    let listed = AgentSandbox::list(&home, &repo).expect("list");
    assert_eq!(listed.len(), 2);

    AgentSandbox::remove(&home, &repo, "agent-a").expect("remove sb0");
    assert!(!sb0.worktree_path.exists());
    let after = AgentSandbox::list(&home, &repo).expect("list after remove");
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].id, "agent-b");

    let swept = AgentSandbox::sweep_stale(&home, Duration::ZERO);
    assert_eq!(swept, 1);
    assert!(AgentSandbox::list(&home, &repo).expect("empty").is_empty());
}

#[test]
fn cow_clones_target_dir_with_isolation_and_higher_disk_threshold() {
    assert_eq!(required_free_space_kib(false), 2 * 1024 * 1024);
    assert_eq!(required_free_space_kib(true), 4 * 1024 * 1024);

    let scratch = scratch_dir();
    let home = scratch.path().join("home");
    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(repo.join("target/debug/deps")).expect("target dir");
    std::fs::create_dir_all(repo.join("node_modules/pkg")).expect("node_modules");
    std::fs::write(repo.join("Cargo.toml"), "[package]\nname = \"demo\"\n").expect("cargo toml");
    std::fs::write(repo.join("target/debug/deps/libdemo.rlib"), b"host-rlib-v1")
        .expect("write rlib");
    std::fs::write(
        repo.join("node_modules/pkg/index.js"),
        b"export default 1;\n",
    )
    .expect("write pkg");
    git_ok(&repo, &["init"]);
    git_ok(&repo, &["config", "user.email", "test@example.com"]);
    git_ok(&repo, &["config", "user.name", "Test"]);
    git_ok(&repo, &["add", "Cargo.toml"]);
    git_ok(&repo, &["commit", "-m", "initial"]);

    let sb = AgentSandbox::create(&home, &repo, Some("with-target")).expect("create sandbox");
    assert!(sb.cargo_target_dir.is_dir());

    let fs_supports_cow = sb.cow_cloned.iter().any(|name| name == "node_modules");
    if fs_supports_cow {
        assert!(
            sb.cow_cloned.iter().any(|name| name == "target"),
            "expected CoW clone of target/ when filesystem supports CoW: {:?}",
            sb.cow_cloned
        );
        // Must clone contents directly into cargo_target_dir, not cargo_target_dir/target/.
        assert!(!sb.cargo_target_dir.join("target").exists());
        let cloned_rlib = sb.cargo_target_dir.join("debug/deps/libdemo.rlib");
        assert_eq!(
            std::fs::read(&cloned_rlib).expect("read cloned rlib"),
            b"host-rlib-v1"
        );
        // Mutating the CoW-cloned target artifact never mutates the host repo's target/.
        std::fs::write(&cloned_rlib, b"sandbox-rlib-v2").expect("mutate cloned rlib");
        assert_eq!(
            std::fs::read(repo.join("target/debug/deps/libdemo.rlib")).expect("read host rlib"),
            b"host-rlib-v1"
        );
        let listed = AgentSandbox::list(&home, &repo).expect("list");
        assert!(listed[0].cow_cloned.iter().any(|name| name == "target"));
    } else {
        // Non-CoW filesystems must NEVER fall back to byte-for-byte copying target/.
        assert!(!sb.cow_cloned.iter().any(|name| name == "target"));
        assert!(!sb.cargo_target_dir.join("debug/deps/libdemo.rlib").exists());
    }

    AgentSandbox::remove(&home, &repo, "with-target").expect("remove sandbox");
}

#[test]
fn failed_target_cow_clone_cleans_partial_dir_without_copying() {
    let scratch = scratch_dir();
    let repo = scratch.path().join("repo");
    let cargo_target_dir = scratch.path().join("sb/target");
    std::fs::create_dir_all(repo.join("target/debug")).expect("repo target");
    std::fs::write(repo.join("target/debug/artifact"), b"big-bytes").expect("write artifact");
    std::fs::create_dir_all(cargo_target_dir.parent().unwrap()).expect("sb parent");

    let cloned = prepare_cargo_target_dir_with(&repo, &cargo_target_dir, |_src, dst| {
        std::fs::create_dir_all(dst.join("partial")).expect("partial dir");
        std::fs::write(dst.join("partial/junk"), b"incomplete").expect("junk");
        false
    })
    .expect("fallback creates fresh empty dir");

    assert!(!cloned);
    assert!(cargo_target_dir.is_dir());
    assert!(
        std::fs::read_dir(&cargo_target_dir)
            .expect("read dir")
            .next()
            .is_none(),
        "failed CoW clone must yield a clean empty cargo_target_dir"
    );
}
