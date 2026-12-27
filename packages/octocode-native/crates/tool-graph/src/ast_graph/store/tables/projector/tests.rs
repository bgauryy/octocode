use super::*;
use octocode_runtime_base::policy::{PolicyError, PolicyErrorCode};

/// No path policy for the root means no test-code rule: the build fails
/// with that error instead of labelling roles by spelling.
#[test]
fn a_failed_path_policy_fails_the_projection_instead_of_falling_back_to_spelling() {
    let failure = PolicyError::new(PolicyErrorCode::Io, "root unreadable");
    let error = test_code_index(Err(failure.clone()))
        .err()
        .expect("no test-code rule without a path policy");
    assert_eq!(error.code, failure.shared_code());
    assert!(
        error.message.contains("root unreadable"),
        "{}",
        error.message
    );
}

#[test]
fn call_and_argument_projections_intern_no_dead_projection_strings_and_share_derivation_version() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    dir.write(
        "app/a.ts",
        "import { b } from './b';\nfunction run(cb: () => number) { return cb(); }\nexport function a() { return run(b) + b(); }\n",
    );
    dir.write("app/b.ts", "export function b() { return 1; }\n");
    let root = dir.0.join("app").canonicalize().expect("root");
    let paths = octocode_runtime_base::test_support::workspace_policy(&dir.0);
    let built = crate::ast_graph::graph::build_graph(
        &crate::ast_graph::graph::GraphScan {
            root,
            ..Default::default()
        },
        &paths,
        &octocode_runtime_base::security::ContentSecurity::new(),
        &octocode_runtime_base::execution::cancel::NeverCancel,
    )
    .expect("build_graph");
    let mut built = built;
    let files = built.nodes.keys().map(String::as_str).collect::<Vec<_>>();
    let workspace = crate::ast_graph::store::workspace::Workspace::discover(
        &built.root,
        &files,
        &BTreeSet::new(),
        &|_| Default::default(),
        &|_| None,
    );
    let projection = super::super::project_with_scip(
        &mut built,
        &workspace,
        &octocode_runtime_base::execution::cancel::NeverCancel,
        None,
    )
    .expect("project");

    // Every `projection:*` string interned in `tables.strings` must actually be
    // referenced by a witness (no dead `projection:N` strings from calls/passes).
    let used_occurrences: BTreeSet<&str> = projection
        .tables
        .witnesses
        .iter()
        .map(|w| projection.tables.str(w.occurrence))
        .collect();
    let dead_projection_strings: Vec<&str> = projection
        .tables
        .strings
        .iter()
        .filter(|text| text.starts_with("projection:") && !used_occurrences.contains(text))
        .collect();
    assert!(
        dead_projection_strings.is_empty(),
        "calls and passes must not intern dead projection strings: {dead_projection_strings:?}"
    );
    // `derivation_version` is interned once and reused by every witness.
    let version_strings: Vec<&str> = projection
        .tables
        .strings
        .iter()
        .filter(|text| text.starts_with("graph-analysis:"))
        .collect();
    assert_eq!(version_strings.len(), 1, "{version_strings:?}");
    let version_id = projection
        .tables
        .witnesses
        .first()
        .expect("witnesses")
        .provenance
        .derivation_version;
    assert!(
        projection
            .tables
            .witnesses
            .iter()
            .all(|w| w.provenance.derivation_version == version_id)
    );
}
