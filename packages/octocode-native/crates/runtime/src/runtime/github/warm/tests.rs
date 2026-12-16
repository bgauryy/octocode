use super::*;
use octocode_runtime_base::policy::path::PathPolicyConfig;
use serde_json::json;

fn checked(rows: Vec<serde_json::Value>) -> Vec<CheckedQuery> {
    rows.into_iter().map(CheckedQuery::checked).collect()
}

fn policy() -> (tempfile::TempDir, PathPolicy) {
    let root = tempfile::tempdir().expect("root");
    let paths = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.path().to_path_buf()),
        ..Default::default()
    })
    .expect("policy");
    (root, paths)
}

#[test]
fn structure_batch_warms_only_shared_unpinned_refs() {
    let (_root, paths) = policy();
    let single = checked(vec![
        json!({"operation": "tree", "owner": "a", "repo": "b", "path": "src"}),
    ]);
    assert!(BatchWarm::plan(ToolId::GhStructure, &single, &paths).is_none());

    let disjoint = checked(vec![
        json!({"operation": "tree", "owner": "a", "repo": "b", "path": "src"}),
        json!({"operation": "tree", "owner": "c", "repo": "d", "path": "docs"}),
    ]);
    assert!(BatchWarm::plan(ToolId::GhStructure, &disjoint, &paths).is_none());

    let pinned = checked(vec![
        json!({"operation": "tree", "owner": "a", "repo": "b", "ref": "0123456789abcdef0123456789abcdef01234567", "path": "src"}),
        json!({"operation": "tree", "owner": "a", "repo": "b", "ref": "0123456789abcdef0123456789abcdef01234567", "path": "docs"}),
    ]);
    assert!(BatchWarm::plan(ToolId::GhStructure, &pinned, &paths).is_none());

    let shared = checked(vec![
        json!({"operation": "tree", "owner": "a", "repo": "b", "path": "src"}),
        json!({"operation": "tree", "owner": "A", "repo": "B", "path": "docs"}),
    ]);
    let warm = BatchWarm::plan(ToolId::GhStructure, &shared, &paths).expect("shared ref warm");
    assert_eq!(warm.refs.len(), 1);
}

#[test]
fn search_code_clone_and_history_batches_warm_shared_movable_refs() {
    let (_root, paths) = policy();

    let search = checked(vec![
        json!({"owner": "a", "repo": "b", "ref": "release/v2", "keywords": ["alpha"]}),
        json!({"owner": "A", "repo": "B", "ref": "release/v2", "keywords": ["beta"]}),
    ]);
    let search_warm =
        BatchWarm::plan(ToolId::GhSearchCode, &search, &paths).expect("search ref warm");
    // Warms both `release/v2` (`line_commit`) and `HEAD` (`index_head`), plus shared `repos/a/b` metadata.
    assert_eq!(search_warm.refs.len(), 2);
    assert_eq!(search_warm.repositories.len(), 1);

    let repo_get = checked(vec![
        json!({"operation": "get", "owner": "a", "repo": "b", "fields": ["defaultBranch"]}),
        json!({"operation": "get", "owner": "A", "repo": "B", "fields": ["license"]}),
    ]);
    let repo_warm =
        BatchWarm::plan(ToolId::GhSearchRepo, &repo_get, &paths).expect("repo get warm");
    assert_eq!(repo_warm.repositories.len(), 1);

    let clone = checked(vec![
        json!({"owner": "a", "repo": "b", "ref": "dev", "paths": ["crates/a"]}),
        json!({"owner": "a", "repo": "b", "ref": "dev", "paths": ["crates/b"]}),
    ]);
    let clone_warm = BatchWarm::plan(ToolId::GhCloneRepo, &clone, &paths).expect("clone ref warm");
    assert_eq!(clone_warm.refs.len(), 1);

    let compare = checked(vec![
        json!({"operation": "compare", "owner": "a", "repo": "b", "baseRef": "v1", "headRef": "main", "include": ["crates/**"]}),
        json!({"operation": "compare", "owner": "a", "repo": "b", "baseRef": "v1", "headRef": "main", "include": ["docs/**"]}),
    ]);
    let history_warm =
        BatchWarm::plan(ToolId::GhGetHistoryItem, &compare, &paths).expect("compare ref warm");
    assert_eq!(history_warm.refs.len(), 1);

    // Single-batch commit reads do not resolve refs ahead, so BatchWarm leaves them alone.
    let single_batch_commit = checked(vec![
        json!({"operation": "commit", "owner": "a", "repo": "b", "ref": "main"}),
        json!({"operation": "commit", "owner": "a", "repo": "b", "ref": "main"}),
    ]);
    assert!(BatchWarm::plan(ToolId::GhGetHistoryItem, &single_batch_commit, &paths).is_none());
}

#[test]
fn search_history_batches_warm_shared_refs_and_repositories_once() {
    let (_root, paths) = policy();

    let single = checked(vec![
        json!({"operation": "commit", "owner": "a", "repo": "b", "ref": "main"}),
    ]);
    assert!(BatchWarm::plan(ToolId::GhSearchHistory, &single, &paths).is_none());

    let disjoint = checked(vec![
        json!({"operation": "commit", "owner": "a", "repo": "b", "ref": "main"}),
        json!({"operation": "commit", "owner": "c", "repo": "d", "ref": "main"}),
    ]);
    assert!(BatchWarm::plan(ToolId::GhSearchHistory, &disjoint, &paths).is_none());

    let pinned_sha = checked(vec![
        json!({"operation": "commit", "owner": "a", "repo": "b", "ref": "0123456789abcdef0123456789abcdef01234567", "path": "src"}),
        json!({"operation": "commit", "owner": "a", "repo": "b", "ref": "0123456789abcdef0123456789abcdef01234567", "path": "docs"}),
    ]);
    assert!(BatchWarm::plan(ToolId::GhSearchHistory, &pinned_sha, &paths).is_none());

    let shared_branch = checked(vec![
        json!({"operation": "commit", "owner": "a", "repo": "b", "ref": "release/v2", "path": "src"}),
        json!({"operation": "commit", "owner": "A", "repo": "B", "ref": "release/v2", "path": "docs"}),
    ]);
    let branch_warm =
        BatchWarm::plan(ToolId::GhSearchHistory, &shared_branch, &paths).expect("shared branch");
    assert_eq!(branch_warm.refs.len(), 1);
    assert_eq!(branch_warm.repositories.len(), 1);

    let shared_default = checked(vec![
        json!({"operation": "commit", "owner": "a", "repo": "b", "path": "src"}),
        json!({"operation": "commit", "owner": "a", "repo": "b", "path": "docs"}),
    ]);
    let default_warm =
        BatchWarm::plan(ToolId::GhSearchHistory, &shared_default, &paths).expect("default branch");
    assert_eq!(default_warm.refs.len(), 1);
    assert_eq!(default_warm.repositories.len(), 1);

    let shared_issues = checked(vec![
        json!({"operation": "issue", "owner": "a", "repo": "b", "keywords": ["panic"]}),
        json!({"operation": "pullRequest", "owner": "A", "repo": "B", "keywords": ["memory"]}),
    ]);
    let repo_warm =
        BatchWarm::plan(ToolId::GhSearchHistory, &shared_issues, &paths).expect("shared repo");
    assert!(repo_warm.refs.is_empty());
    assert_eq!(repo_warm.repositories.len(), 1);
}
