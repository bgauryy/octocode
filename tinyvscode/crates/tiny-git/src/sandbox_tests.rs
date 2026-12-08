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
