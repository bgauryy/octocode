use std::sync::Arc;
use std::time::{Duration, SystemTime};

use octocode_engine::search::walk::GlobalIgnore;
use octocode_runtime_base::test_support::Fixture;

use super::workspace_fingerprint;
use crate::lsp_search::scope;

fn set_past_mtime(path: &std::path::Path, age: Duration) {
    let past = SystemTime::now().checked_sub(age).expect("past");
    std::fs::File::options()
        .write(true)
        .open(path)
        .expect("open")
        .set_modified(past)
        .expect("set_modified");
}

#[test]
fn scope_fingerprint_populates_folded_workspace_projection_in_single_memo_entry() {
    let dir = Fixture::new();
    dir.write("src/index.js", "export const v = 1;\n");
    dir.write("src/bundle.min.js", "export const minified = 1;\n");
    dir.write("package.json", r#"{"name":"pkg"}"#);
    let root = dir.0.as_path().canonicalize().expect("canonical root");
    set_past_mtime(&root.join("src/index.js"), Duration::from_secs(120));
    set_past_mtime(&root.join("src/bundle.min.js"), Duration::from_secs(120));
    set_past_mtime(&root.join("package.json"), Duration::from_secs(120));

    octocode_engine::stamp::settle_written_so_far();
    let include = vec!["*.js".to_owned()];

    // Populate `FINGERPRINTS` through `scope::scope_fingerprint` first.
    let observed = octocode_engine::stamp::settle_clock();
    let _ = scope::scope_fingerprint(
        &scope::FingerprintScope {
            root: &root,
            server_root: None,
            include: &include,
            cargo_caches_unloaded: false,
            global_ignore: GlobalIgnore::NONE,
        },
        observed,
        &|| false,
    )
    .expect("scope fingerprint");

    // Both warm `workspace_fingerprint` calls reuse the folded `Arc<HashSet<PathBuf>>`.
    let first = workspace_fingerprint(&root, &include, GlobalIgnore::NONE, &|| false).expect("ws1");
    let second =
        workspace_fingerprint(&root, &include, GlobalIgnore::NONE, &|| false).expect("ws2");
    assert_eq!(first.digest, second.digest);
    assert!(Arc::ptr_eq(&first.covered, &second.covered));
    assert!(first.covered.contains(&root.join("src/index.js")));
    assert!(!first.covered.contains(&root.join("src/bundle.min.js")));
    assert!(!first.covered.contains(&root.join("package.json")));
}
