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
