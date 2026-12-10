use super::current;
use octocode_engine::types::IgnorePolicy;
use octocode_runtime_base::test_support::{Fixture, workspace_policy};
use octocode_tools_shared::workspace_walk::obtain_snapshot;

#[test]
fn listing_current_delegates_directly_to_shared_workspace_walk_snapshot() {
    let dir = Fixture::new();
    dir.write("src/alpha.ts", "export const alpha = 1;\n");
    dir.write("src/notes.md", "# notes\n");
    dir.write("dist/out.ts", "export const out = 1;\n");
    let root = dir.0.as_path().canonicalize().expect("canonical root");
    let policy = workspace_policy(&root);
    let include = vec!["*.ts".to_owned()];

    octocode_engine::stamp::settle_written_so_far();

    assert!(current(&root.to_string_lossy(), &include, &policy).is_none());

    // Populate only `workspace_walk::SNAPSHOTS` (as localSearch or graphBuild does).
    obtain_snapshot(&root, &policy, IgnorePolicy::default(), true, &[], &|| {
        false
    })
    .expect("snapshot");

    let listed = current(&root.to_string_lossy(), &include, &policy)
        .expect("listing served directly from workspace_walk::SNAPSHOTS");
    assert_eq!(listed.as_ref(), &[root.join("src/alpha.ts")]);
}
