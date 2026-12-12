use super::*;
use octocode_runtime_base::policy::path::PathPolicyConfig;
use serde_json::json;

/// A value secret only by its context (the name assigned it): a
/// fragment judged alone keeps it, the whole-source judgment hides it.
/// Fake values only.
const SOURCE: &str = "pub fn secret_key() -> &'static str {\n    let password = \"q8Zr2Lm5Xv9Tn4Bw7Kp1Hs3D\";\n    password\n}\n";

/// Rows name their paths as `shown_paths` states them: from the
/// workspace inside it, else from the row's `root` (an allowed root
/// outside the workspace, a clone), never from `workspaceRoot`, which an
/// lspSearch row names as one more path under that `root`. Every file a
/// row cites is judged whole, wherever its tree lies.
#[test]
fn every_cited_file_is_judged_whatever_tree_its_row_names_it_from() {
    let dir = tempfile::tempdir().expect("tempdir");
    let base = dir.path().canonicalize().expect("canonical tempdir");
    let (work, other) = (base.join("work"), base.join("other"));
    for tree in [&work, &other] {
        std::fs::create_dir_all(tree.join("rs/src")).expect("mkdir");
        std::fs::write(tree.join("rs/src/lib.rs"), SOURCE).expect("write source");
    }
    let paths = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(work.clone()),
        additional_roots: vec![other.clone()],
        ..Default::default()
    })
    .expect("policy");
    let security = ContentSecurity::new();
    let outside = other.join("rs/src/lib.rs");
    let inside = work.join("rs/src/lib.rs");
    // (query, row data, the file its rows cite)
    let cases = [
        // structureSearch match over a directory of another allowed root.
        (
            json!({"operation":"match","path": other.join("rs")}),
            json!({"root": other, "matchCount": 1, "files":[{"path":"rs/src/lib.rs","matches":["2:\"q8Zr2Lm5Xv9Tn4Bw7Kp1Hs3D\" (in 0)"]}]}),
            &outside,
        ),
        // lspSearch: `workspaceRoot` is one more path under `root`.
        (
            json!({"operation":"references","path": other.join("rs/src/lib.rs"),"symbolName":"secret_key","line":1}),
            json!({"root": other, "workspaceRoot":"rs", "files":[{"path":"rs/src/lib.rs","matches":["1:pub fn secret_key() -> &'static str { (role declaration)"]}]}),
            &outside,
        ),
        // lspSearch row whose anchor lies elsewhere: only the row names the file.
        (
            json!({"operation":"references","path": other.join("rs"),"symbolName":"secret_key","line":1}),
            json!({"root": other, "workspaceRoot":"rs", "files":[{"path":"rs/src/lib.rs","matches":["1:pub fn secret_key() -> &'static str { (role declaration)"]}]}),
            &outside,
        ),
        // Inside the workspace rows name paths from the workspace.
        (
            json!({"operation":"match","path": work.join("rs")}),
            json!({"matchCount": 1, "files":[{"path":"rs/src/lib.rs","matches":["2:\"q8Zr2Lm5Xv9Tn4Bw7Kp1Hs3D\" (in 0)"]}]}),
            &inside,
        ),
        (
            json!({"operation":"references","path": work.join("rs"),"symbolName":"secret_key","line":1}),
            json!({"workspaceRoot":"rs", "files":[{"path":"rs/src/lib.rs","matches":["1:pub fn secret_key() -> &'static str { (role declaration)"]}]}),
            &inside,
        ),
    ];
    for (query, data, cited) in cases {
        let judged = judged_sources(&query, &data, &paths, &security);
        let judged: Vec<&Path> = judged
            .iter()
            .map(octocode_runtime_base::security::JudgedText::path)
            .collect();
        assert_eq!(
            judged,
            vec![cited.as_path()],
            "query {query} row {data}: every file the row cites, and only it, is judged whole"
        );
    }
}
