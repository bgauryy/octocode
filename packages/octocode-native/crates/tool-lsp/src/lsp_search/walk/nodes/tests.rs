use super::*;
use octocode_runtime_base::policy::path::PathPolicyConfig;
use serde_json::json;

/// A result in a dependency directory is withheld although the read
/// policy allows the file; a project file beside it is listed.
#[test]
fn a_node_modules_result_is_not_authorized() {
    let dir = tempfile::tempdir().expect("tempdir");
    let here = std::fs::canonicalize(dir.path()).expect("canonical");
    let dependency = here.join("node_modules/@types/node");
    std::fs::create_dir_all(&dependency).expect("dirs");
    std::fs::write(dependency.join("fs.d.ts"), "").expect("write");
    std::fs::write(here.join("a.ts"), "").expect("write");
    let paths = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(here.clone()),
        ..PathPolicyConfig::default()
    })
    .expect("path policy");
    let mut keys = NodeKeys::new(&paths);
    let result =
        |path: std::path::PathBuf| json!({"to": {"uri": format!("file://{}", path.display())}});
    assert!(keys.authorized(&result(here.join("a.ts"))));
    assert!(!keys.authorized(&result(here.join("node_modules/@types/node/fs.d.ts"))));
}
