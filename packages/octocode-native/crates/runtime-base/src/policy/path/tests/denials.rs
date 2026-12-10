use super::*;

#[test]
fn missing_paths_echo_the_requested_path_not_its_basename() {
    let root = fixture();
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..Default::default()
    })
    .expect("policy");
    // A relative path also names the base it was resolved against, so a path
    // named from another base reads as such; an absolute one names its own.
    for input in ["packages/nope/dir", "./packages/nope/dir"] {
        let error = policy.validate(input).expect_err("missing");
        assert_eq!(error.code, PolicyErrorCode::NotFound);
        assert_eq!(
            error.message,
            "Path does not exist: packages/nope/dir (resolved against the workspace root)"
        );
    }
    let absolute = root.join("gone/file.rs");
    let error = policy.validate(&absolute).expect_err("missing");
    assert_eq!(error.message, "Path does not exist: gone/file.rs");
}

#[test]
fn a_file_used_as_a_directory_is_a_missing_path_that_names_the_cause() {
    let root = fixture();
    std::fs::write(root.join("package.json"), "{}").expect("fixture file");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..Default::default()
    })
    .expect("policy");
    let error = policy
        .validate("package.json/child")
        .expect_err("not a directory");
    assert_eq!(error.code, PolicyErrorCode::NotFound);
    assert_eq!(
        error.message,
        "Path does not exist: package.json/child (a parent of it is a file, not a directory)"
    );
    assert_eq!(
        policy.nearest_existing_dir("package.json/child").as_deref(),
        Some("."),
        "the recovery tree opens the directory that holds the file"
    );
}

#[test]
fn rejects_sensitive_paths_and_directories_as_reads() {
    let root = fixture();
    let secret = root.join(".env");
    std::fs::write(&secret, "TOKEN=x").expect("path policy test setup should succeed");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..Default::default()
    })
    .expect("path policy test setup should succeed");
    assert_eq!(
        policy
            .validate_read(secret)
            .expect_err("path policy should reject the test input")
            .code,
        PolicyErrorCode::IgnoredPath
    );
    assert_eq!(
        policy
            .validate_read(&root)
            .expect_err("path policy should reject the test input")
            .code,
        PolicyErrorCode::NotRegular
    );
    assert_eq!(
        policy
            .validate(&root)
            .expect("path policy test setup should succeed")
            .canonical,
        std::fs::canonicalize(&root).expect("path policy test setup should succeed")
    );
    assert_eq!(
        policy
            .validate("   ")
            .expect_err("path policy should reject the test input")
            .code,
        PolicyErrorCode::EmptyPath
    );
}

#[cfg(unix)]
#[test]
fn rejects_symlink_escape_and_output_under_symlinked_parent() {
    use std::os::unix::fs::symlink;

    let root = fixture();
    let outside = fixture();
    let outside_file = outside.join("secret.txt");
    std::fs::write(&outside_file, "secret").expect("path policy test setup should succeed");
    symlink(&outside_file, root.join("escape.txt")).expect("path policy test setup should succeed");
    symlink(&outside, root.join("escape-dir")).expect("path policy test setup should succeed");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..Default::default()
    })
    .expect("path policy test setup should succeed");
    let escape = policy
        .validate_read(root.join("escape.txt"))
        .expect_err("path policy should reject the test input");
    assert_eq!(escape.code, PolicyErrorCode::SymlinkEscape);
    // The link and where it resolves: outside directories stay withheld,
    // and the message says so instead of a bare name.
    assert!(
        escape.message.starts_with(
            "Symlink 'escape.txt' resolves to '…/secret.txt' (its outside directories withheld), outside"
        ),
        "{}",
        escape.message
    );
    for nul in ["a\0b.txt", "\0"] {
        assert_eq!(
            policy.validate_read(root.join(nul)).expect_err("NUL").code,
            PolicyErrorCode::InvalidInput
        );
        assert_eq!(
            policy
                .validate_output(root.join(nul))
                .expect_err("NUL")
                .code,
            PolicyErrorCode::InvalidInput
        );
    }
    assert_eq!(
        policy
            .validate_output(root.join("escape-dir/new.txt"))
            .expect_err("path policy should reject the test input")
            .code,
        PolicyErrorCode::OutsideAllowedRoots
    );
}

#[cfg(unix)]
#[test]
fn outside_denial_names_the_requested_path_but_never_a_symlink_target() {
    use std::os::unix::fs::symlink;

    let workspace = fixture();
    let outside = fixture();
    let requested = outside.join("app.ts");
    std::fs::write(&requested, "x").expect("write outside fixture");
    symlink(&requested, workspace.join("link.ts")).expect("symlink fixture");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(workspace.clone()),
        ..Default::default()
    })
    .expect("policy");
    let denied = policy.validate_read(&requested).expect_err("outside path");
    assert!(
        denied
            .message
            .contains(&*lexical(&requested).to_string_lossy()),
        "{}",
        denied.message
    );
    let escaped = policy
        .validate_read(workspace.join("link.ts"))
        .expect_err("symlink escape");
    assert!(
        !escaped.message.contains(&*outside.to_string_lossy()),
        "{}",
        escaped.message
    );
}

#[test]
fn relative_outside_denial_echoes_only_the_caller_input() {
    let workspace = fixture();
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(workspace.join("nested")),
        ..Default::default()
    })
    .expect("policy");
    std::fs::create_dir_all(workspace.join("nested")).expect("nested root");
    let denied = policy
        .validate_read("../../outside.txt")
        .expect_err("outside path");
    assert!(
        denied.message.contains("'../../outside.txt'"),
        "{}",
        denied.message
    );
    let prefix = workspace
        .parent()
        .expect("parent")
        .to_string_lossy()
        .into_owned();
    assert!(
        !denied
            .message
            .split(" (allowed")
            .next()
            .unwrap_or_default()
            .contains(&prefix),
        "{}",
        denied.message
    );
}

#[test]
fn outside_read_denial_does_not_reveal_existence() {
    let workspace = fixture();
    let outside = fixture();
    let present = outside.join("present.txt");
    let absent = outside.join("absent.txt");
    std::fs::write(&present, "x").expect("write outside fixture");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(workspace.clone()),
        ..Default::default()
    })
    .expect("policy");
    for path in [present, absent] {
        assert_eq!(
            policy.validate_read(path).expect_err("outside path").code,
            PolicyErrorCode::OutsideAllowedRoots
        );
    }
}

/// Allowed roots are named as `redact` shows them in every build: the
/// workspace as `.`, home roots as `~/...`, never an absolute layout; a root
/// inside another allowed root is left out.
#[test]
fn outside_denial_names_the_allowed_roots_redacted_once_each() {
    let workspace = fixture();
    let home = fixture();
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(workspace.clone()),
        additional_roots: vec![
            home.join(".octocode"),
            home.join(".octocode/tmp/clone"),
            workspace.join("nested"),
        ],
        home_dir: Some(home.clone()),
        ..Default::default()
    })
    .expect("policy");
    let denied = policy
        .validate("/nowhere/at/all.txt")
        .expect_err("outside path");
    assert_eq!(denied.code, PolicyErrorCode::OutsideAllowedRoots);
    assert_eq!(
        denied.message,
        format!(
            "Path '/nowhere/at/all.txt' is outside allowed directories: {}. A path meant inside the workspace is relative to its root, or absolute inside it: structureSearch path \".\" lists the root. Also readable: ~/.octocode.",
            crate::policy::path::messages::OUTSIDE_REFUSED
        )
    );
}

#[test]
fn names_many_sibling_roots_by_their_parent() {
    let workspace = fixture();
    let home = fixture();
    let skills = home.join("skills");
    let few = home.join("few");
    let mut additional_roots = Vec::new();
    for name in ["a", "b", "c", "d", "e"] {
        std::fs::create_dir_all(skills.join(name)).expect("skill dir");
        additional_roots.push(skills.join(name));
    }
    for name in ["x", "y"] {
        std::fs::create_dir_all(few.join(name)).expect("few dir");
        additional_roots.push(few.join(name));
    }
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(workspace.clone()),
        additional_roots,
        home_dir: Some(home.clone()),
        ..Default::default()
    })
    .expect("policy");
    let message = policy
        .validate("/nowhere/at/all.txt")
        .expect_err("outside path")
        .message;
    assert!(
        message.contains(&format!("{}/* (5 folders)", policy.redact(&skills))),
        "{message}"
    );
    assert!(message.contains(&policy.redact(few.join("x"))), "{message}");
    assert!(message.contains(&policy.redact(few.join("y"))), "{message}");
    assert!(
        !message.contains(&policy.redact(skills.join("a"))),
        "{message}"
    );
}

/// A denial outside every root is `refused`: policy, not a wrong request.
/// Its text says so as its class does, and names a workspace path only as
/// another request, for a caller who meant one.
#[test]
fn an_outside_denial_says_it_is_refused_as_its_class_does() {
    use crate::id::error_codes::{ErrorClass, class};
    let workspace = fixture();
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(workspace.clone()),
        ..Default::default()
    })
    .expect("policy");
    let denied = policy
        .validate("/nowhere/at/all.txt")
        .expect_err("outside path");
    assert_eq!(class(denied.shared_code()), ErrorClass::Refused);
    let (first, _) = denied.message.split_once(". ").expect("sentences");
    assert!(
        first.ends_with(crate::policy::path::messages::OUTSIDE_REFUSED),
        "{}",
        denied.message
    );
}
