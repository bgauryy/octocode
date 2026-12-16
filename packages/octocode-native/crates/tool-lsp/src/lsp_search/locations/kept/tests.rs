//! A later page proves the files of its rows unchanged by their stamps.

use super::*;
use octocode_runtime_base::policy::path::{PathPolicy, PathPolicyConfig};

fn walked(entries: Vec<Value>, digests: BTreeMap<String, FileRead>) -> Walked {
    Walked {
        kind: "references".to_owned(),
        provider: "referencesProvider".to_owned(),
        salt: None,
        budget: 0,
        grouped: false,
        context: false,
        locations: Vec::new(),
        windows: entries.iter().map(|_| None).collect(),
        sizes: vec![0; entries.len()],
        entries,
        unresolved: 0,
        digests,
        replay: std::sync::Mutex::new(None),
    }
}

/// A file that still has the stamp it had before page 1 read it is not
/// read again by a later page; a file whose stamp moved is read and
/// compared, and an edit makes the page stale.
#[tokio::test]
async fn a_later_page_reads_only_the_files_whose_stamp_moved() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().canonicalize().expect("root");
    let (a, b) = (root.join("a.ts"), root.join("b.ts"));
    std::fs::write(&a, "export const a = 1;\n").expect("write a");
    std::fs::write(&b, "export const b = 1;\n").expect("write b");
    octocode_engine::stamp::settle_written_so_far();
    let paths = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..PathPolicyConfig::default()
    })
    .expect("path policy");
    let entries = vec![
        serde_json::json!({ "path": a.to_string_lossy() }),
        serde_json::json!({ "path": b.to_string_lossy() }),
        serde_json::json!({ "path": a.to_string_lossy() }),
    ];
    let mut first = SourceCache::new(&paths);
    let digests = Walked::file_digests(&entries, &mut first).await;
    assert_eq!(first.reads(), 2, "each file read once");
    let walked = walked(entries, digests);

    let mut later = SourceCache::new(&paths);
    assert!(walked.unserved_unchanged(0, &mut later).await);
    assert_eq!(
        later.reads(),
        0,
        "unchanged files are proven by their stamps"
    );

    std::fs::write(&b, "export const b = 22;\n").expect("edit b");
    let mut edited = SourceCache::new(&paths);
    assert!(
        !walked.unserved_unchanged(0, &mut edited).await,
        "an edit is stale"
    );
    assert_eq!(edited.reads(), 1, "only the file whose stamp moved is read");
}
