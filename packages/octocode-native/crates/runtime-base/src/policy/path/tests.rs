use super::*;

mod allowed_credential_files;
mod credential_directories;
mod denials;
mod os_errors;
mod read_filter;
mod redacted_names;

/// A temporary directory for one test, removed when it drops, also when an
/// assertion fails first. It reads as the path it holds.
struct Fixture {
    path: PathBuf,
    _dir: tempfile::TempDir,
}

impl std::ops::Deref for Fixture {
    type Target = PathBuf;

    fn deref(&self) -> &PathBuf {
        &self.path
    }
}

impl AsRef<Path> for Fixture {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

fn fixture() -> Fixture {
    let dir = tempfile::Builder::new()
        .prefix("octocode-policy-")
        .tempdir()
        .expect("path policy test setup should succeed");
    Fixture {
        path: dir.path().to_path_buf(),
        _dir: dir,
    }
}

/// B239a, a regression guard on every platform (it passes on current code):
/// a request by a lexical 8.3 short name (`CREDEN~1.JSO`) that resolves to
/// the real withheld file (`credentials.json`) is still refused, because the
/// resolved path is checked as well as the lexical one. The Windows
/// resolution of a real short name is not exercised here.
#[test]
fn a_short_name_resolving_to_a_withheld_file_is_refused() {
    let root = fixture();
    let real = root.join("credentials.json");
    std::fs::write(&real, "apiVersion: v1\n").expect("fixture file");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..Default::default()
    })
    .expect("policy");
    let real = std::fs::canonicalize(real).expect("canonical");
    let error = policy
        .validate_resolved(
            Path::new("CREDEN~1.JSO"),
            &root.join("CREDEN~1.JSO"),
            real,
            Access::RegularFile,
        )
        .expect_err("the resolved file is withheld");
    assert_eq!(error.code, PolicyErrorCode::IgnoredPath);
}

#[cfg(windows)]
#[test]
fn native_windows_separators_resolve_to_the_same_file() {
    let root = tempfile::tempdir().expect("fixture");
    std::fs::create_dir(root.path().join("dir")).expect("directory");
    std::fs::write(root.path().join("dir/file.txt"), "content").expect("file");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.path().to_path_buf()),
        ..Default::default()
    })
    .expect("policy");
    let forward = policy
        .validate_read("dir/file.txt")
        .expect("forward separator");
    let backward = policy
        .validate_read(r"dir\file.txt")
        .expect("backward separator");
    assert_eq!(forward.canonical, backward.canonical);
}

#[cfg(unix)]
#[test]
fn literal_backslash_paths_do_not_resolve_to_directory_siblings() {
    let root = tempfile::tempdir().expect("fixture");
    let literal = root.path().join("back\\slash.txt");
    let nested = root.path().join("back/slash.txt");
    std::fs::create_dir(root.path().join("back")).expect("directory");
    std::fs::write(&literal, "literal filename").expect("literal file");
    std::fs::write(&nested, "directory sibling").expect("nested file");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.path().to_path_buf()),
        ..Default::default()
    })
    .expect("policy");
    for requested in [Path::new("back\\slash.txt"), literal.as_path()] {
        let validated = policy.validate_read(requested).expect("literal read");
        assert_eq!(
            std::fs::read_to_string(&validated.canonical).expect("read"),
            "literal filename"
        );
        assert_eq!(
            policy.workspace_relative(&validated.canonical).as_deref(),
            Some("back\\slash.txt")
        );
        assert_eq!(policy.redact(requested), "back\\slash.txt");
    }
    let validated = policy.validate_read("back/slash.txt").expect("nested read");
    assert_eq!(
        std::fs::read_to_string(validated.canonical).expect("read"),
        "directory sibling"
    );
}

/// A walk's discovery decisions equal `permits_discovery` for every
/// entry: plain files, directories, sensitive names, and symlinks that
/// stay inside or escape the allowed roots.
#[cfg(unix)]
#[test]
fn walk_discovery_matches_permits_discovery_for_every_entry() {
    let root = fixture();
    let outside = fixture();
    std::fs::create_dir_all(root.join("src/nested")).expect("dirs");
    std::fs::write(root.join("src/lib.rs"), "x").expect("file");
    std::fs::write(root.join("src/nested/.env.production"), "x").expect("sensitive");
    std::fs::create_dir_all(root.join(".ssh")).expect("credential dir");
    std::fs::write(outside.join("secret.txt"), "x").expect("outside");
    std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("src/escape"))
        .expect("escaping link");
    std::os::unix::fs::symlink(root.join("src/lib.rs"), root.join("src/inside"))
        .expect("inner link");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..Default::default()
    })
    .expect("policy");
    let walk = policy.discovery_walk();
    for entry in [
        "src",
        "src/lib.rs",
        "src/nested",
        "src/nested/.env.production",
        ".ssh",
        "src/escape",
        "src/inside",
        "src/missing.rs",
    ] {
        let path = root.join(entry);
        assert_eq!(
            walk.permits_entry(&path, None),
            policy.permits_discovery(&path),
            "{entry}"
        );
    }
}

/// A walk that visits each directory before its entries (as every local
/// walk does) resolves real paths top-down: one canonicalization for the
/// whole tree, with every decision still equal to `permits_discovery`,
/// under a root reached through a symlinked ancestor (`/var` →
/// `/private/var` on macOS) and beside links that stay in or escape.
#[cfg(unix)]
#[test]
fn a_top_down_walk_canonicalizes_once_and_decides_as_permits_discovery() {
    let root = fixture();
    let outside = fixture();
    std::fs::write(outside.join("secret.txt"), "x").expect("outside");
    let mut entries = Vec::new();
    for top in ["a", "b"] {
        for mid in ["c", "d"] {
            let dir = format!("{top}/{mid}/deep");
            std::fs::create_dir_all(root.join(&dir)).expect("dirs");
            std::fs::write(root.join(&dir).join("lib.rs"), "x").expect("file");
            std::fs::write(root.join(&dir).join(".env.local"), "x").expect("sensitive");
            entries.extend([
                top.to_owned(),
                format!("{top}/{mid}"),
                dir.clone(),
                format!("{dir}/lib.rs"),
                format!("{dir}/.env.local"),
            ]);
        }
    }
    std::fs::create_dir_all(root.join("a/.ssh")).expect("credential dir");
    std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("a/c/escape"))
        .expect("escaping link");
    std::os::unix::fs::symlink(root.join("b"), root.join("a/inside")).expect("inner link");
    entries.extend(["a/.ssh".into(), "a/c/escape".into(), "a/inside".into()]);
    entries.sort();
    entries.dedup();
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..Default::default()
    })
    .expect("policy");
    let walk = policy.discovery_walk();
    let before = walk::CANONICALIZED.with(std::cell::Cell::get);
    for entry in &entries {
        let path = root.join(entry);
        let kind = std::fs::symlink_metadata(&path)
            .ok()
            .map(|meta| meta.file_type());
        assert_eq!(
            walk.permits_entry(&path, kind),
            policy.permits_discovery(&path),
            "{entry}"
        );
    }
    let canonicalized = walk::CANONICALIZED.with(std::cell::Cell::get) - before;
    assert_eq!(canonicalized, 1, "only the walk root's parent");
}

#[test]
fn newly_created_allowed_root_uses_its_resolved_parent_without_allowing_siblings() {
    let root = fixture();
    let allowed = root.join("new").join("home");
    let sibling = root.join("new").join("other");
    let policy = PathPolicy::new(PathPolicyConfig {
        additional_roots: vec![allowed.clone()],
        ..Default::default()
    })
    .expect("policy");
    assert!(!allowed.exists());
    std::fs::create_dir_all(&allowed).expect("new root");
    assert!(policy.validate_output(allowed.join("tmp/clone")).is_ok());
    assert!(policy.validate_output(&sibling).is_err());
}

/// A configured root that does not exist yet (`local.graphHome` before its
/// first build) admits outputs at and under it, though its existing parent
/// lies outside every root; that parent and the root's siblings stay denied.
#[test]
fn an_allowed_root_not_created_yet_admits_outputs_under_it_only() {
    let root = fixture();
    let allowed = root.join("new").join("home");
    let policy = PathPolicy::new(PathPolicyConfig {
        additional_roots: vec![allowed.clone()],
        ..Default::default()
    })
    .expect("policy");
    assert!(!allowed.exists());
    let real = std::fs::canonicalize(&root)
        .expect("fixture")
        .join("new/home");
    let at = policy.validate_output(&allowed).expect("the root itself");
    assert_eq!(at.canonical, real);
    let under = policy
        .validate_output(allowed.join("graph/latest"))
        .expect("under the root");
    assert_eq!(under.canonical, real.join("graph/latest"));
    assert!(policy.validate_output(root.join("new/other")).is_err());
    assert!(policy.validate_output(root.join("new")).is_err());
    assert!(!root.join("new").exists(), "validation creates nothing");
}

#[cfg(unix)]
#[test]
fn new_allowed_root_redirected_by_symlink_is_still_denied() {
    let root = fixture();
    let allowed = root.join("new").join("home");
    let outside = fixture();
    let policy = PathPolicy::new(PathPolicyConfig {
        additional_roots: vec![allowed.clone()],
        ..Default::default()
    })
    .expect("policy");
    std::fs::create_dir_all(allowed.parent().expect("parent")).expect("parent directory");
    std::os::unix::fs::symlink(&outside, &allowed).expect("redirect root");
    assert!(policy.validate_output(allowed.join("tmp/clone")).is_err());
}

/// RV-GRAPH2 F2: a root that is a dangling symlink is an existing entry,
/// not a directory still to create: a write through it would land at its
/// target outside every root, so it and everything under it are refused.
#[cfg(unix)]
#[test]
fn an_allowed_root_that_is_a_dangling_symlink_is_denied() {
    let root = fixture();
    let outside = fixture();
    let target = outside.join("missing");
    let allowed = root.join("new").join("home");
    let policy = PathPolicy::new(PathPolicyConfig {
        additional_roots: vec![allowed.clone()],
        ..Default::default()
    })
    .expect("policy");
    std::fs::create_dir_all(root.join("new")).expect("parent directory");
    std::os::unix::fs::symlink(&target, &allowed).expect("dangling root");
    let at = policy.validate_output(&allowed);
    let under = policy.validate_output(allowed.join("graph/latest"));
    assert!(at.is_err(), "{at:?}");
    assert!(under.is_err(), "{under:?}");
    assert!(!target.exists(), "validation creates nothing");
}

/// The same inside an existing root: a dangling symlink as the final
/// component names its outside target, so an output there is refused.
#[cfg(unix)]
#[test]
fn a_dangling_symlink_inside_an_allowed_root_is_denied_as_output() {
    let root = fixture();
    let outside = fixture();
    let policy = PathPolicy::new(PathPolicyConfig {
        additional_roots: vec![root.clone()],
        ..Default::default()
    })
    .expect("policy");
    std::os::unix::fs::symlink(outside.join("planted"), root.join("lock")).expect("dangling");
    let lock = policy.validate_output(root.join("lock"));
    let under = policy.validate_output(root.join("lock/inner"));
    assert!(lock.is_err(), "{lock:?}");
    assert!(under.is_err(), "{under:?}");
    assert!(policy.validate_output(root.join("fresh/file")).is_ok());
}

#[test]
fn permits_regular_workspace_files_and_redacts_the_workspace_prefix() {
    let root = fixture();
    let file = root.join("source.rs");
    std::fs::write(&file, "safe").expect("path policy test setup should succeed");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..Default::default()
    })
    .expect("path policy test setup should succeed");
    let result = policy
        .validate_read(&file)
        .expect("path policy test setup should succeed");
    assert_eq!(
        result.canonical,
        std::fs::canonicalize(&file).expect("path policy test setup should succeed")
    );
    assert_eq!(result.display, "source.rs");
    assert_eq!(
        policy.redact(root.join("src/sub/../a.ts")),
        Path::new("src").join("a.ts").to_string_lossy()
    );
}

#[test]
fn home_is_not_allowed_unless_opted_in() {
    let workspace = fixture();
    let home = fixture();
    let outside = home.join("notes.txt");
    std::fs::write(&outside, "x").expect("path policy test setup should succeed");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(workspace.clone()),
        home_dir: Some(home.clone()),
        include_home: false,
        ..Default::default()
    })
    .expect("path policy test setup should succeed");
    assert!(
        !policy
            .allowed_roots()
            .iter()
            .any(|root| *home == *root || home.starts_with(root)),
        "home must not be a default allowed root"
    );
    assert_eq!(
        policy
            .validate_read(&outside)
            .expect_err("home read must be denied by default")
            .code,
        PolicyErrorCode::OutsideAllowedRoots
    );
    let opted = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(workspace.clone()),
        home_dir: Some(home.clone()),
        include_home: true,
        ..Default::default()
    })
    .expect("path policy test setup should succeed");
    assert!(
        opted.validate_read(&outside).is_ok(),
        "explicit include_home must grant home access"
    );
}

#[test]
fn relative_paths_resolve_against_the_workspace_root_not_the_process_cwd() {
    let workspace = fixture();
    std::fs::create_dir_all(workspace.join("src")).expect("src dir");
    std::fs::write(workspace.join("src/a.ts"), "x").expect("write fixture");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(workspace.clone()),
        ..Default::default()
    })
    .expect("policy");
    let read = policy
        .validate_read("src/a.ts")
        .expect("relative path must resolve under WORKSPACE_ROOT");
    assert_eq!(
        read.canonical,
        std::fs::canonicalize(workspace.join("src/a.ts")).expect("canonical")
    );
    assert_eq!(read.display, "src/a.ts");
    let dir = policy.validate(".").expect("`.` is the workspace root");
    assert_eq!(
        dir.canonical,
        std::fs::canonicalize(&workspace).expect("canonical")
    );
}

#[test]
fn additional_roots_are_allowed_and_builtin_ignores_still_apply() {
    // `local.allowedPaths` reaches the policy as `additional_roots`.
    let workspace = fixture();
    let extra = fixture();
    let visible = extra.join("notes.txt");
    let sensitive = extra.join("terraform.tfstate");
    std::fs::write(&visible, "value").expect("write fixture");
    std::fs::write(&sensitive, "value").expect("write fixture");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(workspace.clone()),
        additional_roots: vec![extra.clone()],
        ..Default::default()
    })
    .expect("policy");
    assert!(policy.validate_read(&visible).is_ok());
    assert_eq!(
        policy
            .validate_read(&sensitive)
            .expect_err("built-in ignore must apply under additional roots")
            .code,
        PolicyErrorCode::IgnoredPath
    );
}

#[test]
fn nearest_existing_dir_names_the_closest_admitted_parent() {
    let root = fixture();
    std::fs::create_dir_all(root.join("src/a")).expect("dirs");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..Default::default()
    })
    .expect("policy");
    assert_eq!(
        policy.nearest_existing_dir("src/nativ/x.rs").as_deref(),
        Some("src")
    );
    assert_eq!(
        policy.nearest_existing_dir("src/a/missing").as_deref(),
        Some("src/a")
    );
    assert_eq!(policy.nearest_existing_dir("nope").as_deref(), Some("."));
}

#[test]
fn nearest_existing_dir_stops_at_policy_root() {
    let root = fixture();
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.join("ws")),
        ..Default::default()
    })
    .expect("policy");
    std::fs::create_dir_all(root.join("ws")).expect("ws");
    // The temp dir above the workspace exists but is outside the policy.
    let outside = root.join("elsewhere/missing");
    assert_eq!(
        policy.nearest_existing_dir(&outside.to_string_lossy()),
        None
    );
}

/// A missing path that repeats a run of its own folders (a row path joined
/// onto a folder it already starts with) names the path without the repeat
/// when that one exists; a missing path with no such reading names none.
#[test]
fn a_missing_path_with_a_repeated_folder_names_the_one_that_exists() {
    let dir = tempfile::tempdir().expect("workspace");
    let root = dir.path().canonicalize().expect("canonical workspace");
    std::fs::create_dir_all(root.join("tsx/packages")).expect("folders");
    std::fs::write(root.join("tsx/packages/a.ts"), "x").expect("file");
    let paths = crate::test_support::workspace_policy(&root);
    let error = paths
        .validate(root.join("tsx/tsx/packages/a.ts"))
        .expect_err("the doubled path is missing");
    assert!(
        error.message.contains("tsx/packages/a.ts exists"),
        "{}",
        error.message
    );
    let other = paths
        .validate(root.join("tsx/packages/b.ts"))
        .expect_err("missing");
    assert!(!other.message.contains("exists"), "{}", other.message);
}

/// A missing search or listing root that repeats a run of its folders
/// names the one folder that exists without the repeat. A folder that
/// really repeats its name is read as asked, and a missing path with no
/// such reading names none.
#[test]
fn a_missing_root_with_a_repeated_folder_names_the_one_that_exists() {
    let dir = tempfile::tempdir().expect("workspace");
    let root = dir.path().canonicalize().expect("canonical workspace");
    std::fs::create_dir_all(root.join("python/django/utils")).expect("folders");
    std::fs::create_dir_all(root.join("real/real/src")).expect("folders");
    let paths = crate::test_support::workspace_policy(&root);
    for (asked, read) in [
        ("python/python/django", "python/django"),
        ("python/python/django/utils", "python/django/utils"),
        ("python/django/python/django/utils", "python/django/utils"),
    ] {
        let strict = paths
            .validate(root.join(asked))
            .expect_err("missing as asked");
        assert_eq!(strict.code, PolicyErrorCode::NotFound);
        assert!(
            strict.message.contains(&format!("{read} exists")),
            "{}",
            strict.message
        );
    }
    let real = paths.validate(root.join("real/real/src")).expect("exists");
    assert_eq!(real.canonical, root.join("real/real/src"));
    let missing = paths
        .validate(root.join("python/flask"))
        .expect_err("no reading");
    assert_eq!(missing.code, PolicyErrorCode::NotFound);
    assert!(!missing.message.contains("exists"), "{}", missing.message);
}

#[cfg(unix)]
#[test]
fn validated_metadata_is_the_canonical_entrys_and_refusals_are_unchanged() {
    let root = fixture();
    let file = root.join("source.rs");
    std::fs::write(&file, "safe").expect("path policy test setup should succeed");
    std::fs::create_dir(root.join("dir")).expect("path policy test setup should succeed");
    std::os::unix::fs::symlink(&file, root.join("link.rs"))
        .expect("path policy test setup should succeed");
    std::fs::write(root.join(".env"), "TOKEN=x").expect("path policy test setup should succeed");
    std::os::unix::fs::symlink(root.join(".env"), root.join("alias"))
        .expect("path policy test setup should succeed");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..Default::default()
    })
    .expect("path policy test setup should succeed");
    let (validated, meta) = policy
        .validate_with_metadata(root.join("link.rs"))
        .expect("a link to a workspace file validates");
    let on_disk = std::fs::symlink_metadata(&validated.canonical)
        .expect("path policy test setup should succeed");
    assert!(meta.is_file() && on_disk.is_file());
    assert_eq!(meta.len(), on_disk.len());
    assert!(
        policy
            .validate_with_metadata(root.join("dir"))
            .expect("a directory validates")
            .1
            .is_dir()
    );
    // The same refusals as `validate`: a withheld file, by its name or a link.
    for withheld in [root.join(".env"), root.join("alias")] {
        let plain = policy.validate(&withheld).expect_err("withheld");
        let with_meta = policy
            .validate_with_metadata(&withheld)
            .expect_err("withheld");
        assert_eq!(plain.code, with_meta.code);
        assert_eq!(plain.message, with_meta.message);
    }
    assert_eq!(
        policy
            .validate_read(root.join("dir"))
            .expect_err("not a file")
            .code,
        PolicyErrorCode::NotRegular
    );
}
