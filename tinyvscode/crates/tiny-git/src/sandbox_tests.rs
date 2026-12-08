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

    // A stale sandbox holding an agent's uncommitted work is kept; once clean, it goes.
    let sb1_file = after[0].worktree_path.join("src.txt");
    std::fs::write(&sb1_file, "agent work\n").expect("dirty sb1");
    assert_eq!(AgentSandbox::sweep_stale(&home, Duration::ZERO), 0);
    std::fs::write(&sb1_file, "main-v1\n").expect("clean sb1");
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

#[test]
fn parse_windows_diskfree_bytes_handles_fsutil_localized_and_powershell() {
    use sandbox_win::{parse_windows_diskfree_bytes, windows_drive_letter};

    // Standard Windows 10/11 English fsutil output prefers quota-available bytes.
    let en_win11 = "\
Total free bytes        : 128,456,789,012 (119.6 GB)\r\n\
Total bytes             : 511,000,000,000 (475.9 GB)\r\n\
Total quota free bytes  : 120,000,000,000 (111.8 GB)\r\n";
    assert_eq!(
        parse_windows_diskfree_bytes(en_win11),
        Some(120_000_000_000)
    );

    // Older English fsutil output without separators.
    let en_legacy = "\
Total # of free bytes        : 9876543210\n\
Total # of bytes             : 50000000000\n\
Total # of avail free bytes  : 8765432100\n";
    assert_eq!(parse_windows_diskfree_bytes(en_legacy), Some(8_765_432_100));

    // German localized fsutil output with dot thousands separators.
    let de = "\
Gesamtzahl freier Bytes        : 128.456.789.012 (119,6 GB)\r\n\
Gesamtzahl Bytes               : 511.000.000.000 (475,9 GB)\r\n\
Verfügbare freie Bytes gesamt  : 115.000.000.000 (107,1 GB)\r\n";
    assert_eq!(parse_windows_diskfree_bytes(de), Some(115_000_000_000));

    // French localized fsutil output with narrow NBSP thousands separators.
    let fr = "\
Nombre total d'octets libres        : 128\u{202f}456\u{202f}789\u{202f}012 (119,6 Go)\n\
Nombre total d'octets               : 511\u{202f}000\u{202f}000\u{202f}000 (475,9 Go)\n\
Nombre total d'octets libres dispo. : 110\u{202f}000\u{202f}000\u{202f}000 (102,4 Go)\n";
    assert_eq!(parse_windows_diskfree_bytes(fr), Some(110_000_000_000));

    // PowerShell `[System.IO.DriveInfo]::new('C').AvailableFreeSpace` scalar & keyed output.
    assert_eq!(
        parse_windows_diskfree_bytes("  536870912\r\n"),
        Some(536_870_912)
    );
    assert_eq!(
        parse_windows_diskfree_bytes("AvailableFreeSpace : 4294967296\r\n"),
        Some(4_294_967_296)
    );

    // Malformed / error output must return None (never misparse decimals as bytes).
    assert_eq!(parse_windows_diskfree_bytes(""), None);
    assert_eq!(
        parse_windows_diskfree_bytes("Error: Access is denied."),
        None
    );
    assert_eq!(
        parse_windows_diskfree_bytes("Total free bytes : 119.6 GB"),
        None
    );

    assert_eq!(windows_drive_letter(Path::new(r"c:\Users\dev")), Some('C'));
    assert_eq!(windows_drive_letter(Path::new(r"\\?\d:\work")), Some('D'));
    assert_eq!(windows_drive_letter(Path::new("/Users/dev")), None);
}

#[test]
fn free_disk_threshold_refuses_low_space_for_target_and_non_target() {
    use sandbox_win::parse_windows_diskfree_bytes;

    let probe = Path::new(r"C:\");

    // Without target/: < 512 MiB (e.g. 400 MiB) is refused; >= 2 GiB is allowed.
    let low_400m_bytes = parse_windows_diskfree_bytes("419430400\r\n").unwrap();
    let err_no_target = check_free_space_kib(low_400m_bytes / 1024, false, probe).unwrap_err();
    assert!(
        err_no_target
            .to_string()
            .contains("refusing to create sandbox")
    );
    assert!(check_free_space_kib(2 * 1024 * 1024, false, probe).is_ok());

    // With target/: < 4 GiB (e.g. 3 GiB) is refused; >= 4 GiB is allowed.
    let fsutil_3g = "\
Total free bytes        : 3,221,225,472 (3.0 GB)\r\n\
Total bytes             : 511,000,000,000 (475.9 GB)\r\n\
Total quota free bytes  : 3,221,225,472 (3.0 GB)\r\n";
    let avail_3g_kib = parse_windows_diskfree_bytes(fsutil_3g).unwrap() / 1024;
    assert!(check_free_space_kib(avail_3g_kib, false, probe).is_ok());
    let err_target = check_free_space_kib(avail_3g_kib, true, probe).unwrap_err();
    assert!(err_target.to_string().contains("4096 MiB"));
    assert!(check_free_space_kib(4 * 1024 * 1024, true, probe).is_ok());
}

#[test]
fn windows_junction_and_cow_policy_restricts_junctions_to_immutable_pnpm_store() {
    use sandbox_win::{
        WindowsDirStrategy, materialize_windows_dir_with, validate_junction_paths,
        windows_dir_strategy,
    };

    assert_eq!(
        windows_dir_strategy(".pnpm-store"),
        WindowsDirStrategy::CowOrJunction
    );
    assert_eq!(windows_dir_strategy("target"), WindowsDirStrategy::CowOnly);
    assert_eq!(
        windows_dir_strategy("node_modules"),
        WindowsDirStrategy::CowOnly
    );
    assert_eq!(windows_dir_strategy(".venv"), WindowsDirStrategy::CowOnly);

    let src = Path::new(r"C:\repo\.pnpm-store");
    let dst = Path::new(r"C:\sb\tree\.pnpm-store");

    // `.pnpm-store`: falls back to junction when CoW fails.
    let mut junction_called = false;
    let ok = materialize_windows_dir_with(
        ".pnpm-store",
        src,
        dst,
        |_, _| false,
        |_, _| {
            junction_called = true;
            true
        },
    );
    assert!(ok && junction_called);

    // `.pnpm-store`: skips junction when Dev Drive CoW succeeds.
    let mut junction_after_cow = false;
    let ok_cow = materialize_windows_dir_with(
        ".pnpm-store",
        src,
        dst,
        |_, _| true,
        |_, _| {
            junction_after_cow = true;
            true
        },
    );
    assert!(ok_cow && !junction_after_cow);

    // Mutable `target/` and `node_modules` NEVER invoke junction even when CoW fails.
    for mutable in ["target", "node_modules", ".venv"] {
        let mut called = false;
        let res = materialize_windows_dir_with(
            mutable,
            Path::new(r"C:\repo\dir"),
            Path::new(r"C:\sb\dir"),
            |_, _| false,
            |_, _| {
                called = true;
                true
            },
        );
        assert!(!res && !called, "{mutable} must never be junction-aliased");
    }

    // Path validator blocks cmd.exe metacharacters.
    assert!(validate_junction_paths(src, dst));
    assert!(!validate_junction_paths(Path::new(r"C:\a&whoami"), dst));
    assert!(!validate_junction_paths(src, Path::new("C:\\sb\\bad|pipe")));
}
