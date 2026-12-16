use super::*;
use crate::policy::path::PathPolicyConfig;

fn policy() -> PathPolicy {
    PathPolicy::new(PathPolicyConfig {
        ..PathPolicyConfig::default()
    })
    .expect("policy")
}

/// Every name that identifies a file is judged by the one decision: the path,
/// a rename's old path and a link's target.
#[test]
fn any_name_of_a_file_withholds_its_text() {
    let table: &[(&str, Option<&str>, Option<&str>, bool)] = &[
        ("src/lib.rs", None, None, false),
        (".pgpass", None, None, true),
        ("notes.txt", Some(".netrc"), None, true),
        ("env", None, Some(".env"), true),
        ("env", None, Some("config/defaults.txt"), false),
        ("a.txt", Some("b.txt"), Some("c.txt"), false),
        ("a.txt", Some("b.txt"), Some(".ssh/config"), true),
    ];
    for &(path, previous, target, withheld) in table {
        assert_eq!(
            policy().withheld_text(path, previous, target),
            withheld,
            "{path} {previous:?} {target:?}"
        );
        assert_eq!(
            withheld_text_by_default(path, previous, target),
            withheld,
            "default: {path} {previous:?} {target:?}"
        );
    }
}

/// Direct paths, rename sources and link targets use the same denylist.
#[test]
fn credential_names_never_open() {
    let policy = policy();
    for path in [
        ".env",
        ".env.example",
        "credentials.json",
        "id_rsa",
        ".ssh/config",
    ] {
        assert!(policy.withheld_text(path, None, None));
        assert!(policy.withheld_text("ordinary.txt", Some(path), None));
        assert!(policy.withheld_text("ordinary.txt", None, Some(path)));
    }
}

#[test]
fn repository_paths_are_rooted_before_normalizing_parent_components() {
    use crate::policy::discovery::repository_path;
    for spelling in ["../../.env", "a/../../../.env", "..\\..\\.env"] {
        assert_eq!(repository_path(spelling), Path::new("/.env"));
        assert!(policy().withholds_repository_file(spelling));
    }
}

#[test]
fn every_literal_file_rule_agrees_for_reads_walks_and_repository_paths() {
    use crate::policy::discovery::{CREDENTIAL_FILE_EXTENSIONS, CREDENTIAL_FILE_NAMES};
    let root = tempfile::tempdir().unwrap();
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.path().to_owned()),
        ..Default::default()
    })
    .unwrap();
    let walk = policy.discovery_walk();
    assert!(walk.permits_entry(
        root.path(),
        Some(std::fs::metadata(root.path()).unwrap().file_type())
    ));
    let names = CREDENTIAL_FILE_NAMES
        .iter()
        .map(|name| (*name).to_owned())
        .chain(
            CREDENTIAL_FILE_EXTENSIONS
                .iter()
                .map(|suffix| format!("file{suffix}")),
        );
    for name in names {
        for name in [name.clone(), format!("{name}.bak.old")] {
            let path = root.path().join(&name);
            std::fs::write(&path, "synthetic fixture").unwrap();
            assert!(policy.validate_read(&path).is_err(), "{name}");
            assert!(
                !walk.permits_entry(&path, Some(std::fs::metadata(&path).unwrap().file_type())),
                "{name}"
            );
            assert!(policy.withholds_repository_file(&name), "{name}");
            assert!(withheld_text_by_default(&name, None, None), "{name}");
        }
    }
}
