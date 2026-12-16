//! Release-source labels, source leads and repair leads.
use super::{label_release_source, retraction_warning, source_warning};
use crate::artifact::types::Retraction;
use crate::artifact::{ArtifactItem, TagAbsence};
use octocode_contract_types::ArtifactType;
use octocode_test_support::json_fixture;
use serde_json::json;

fn item(artifact_type: ArtifactType, repository: &str) -> ArtifactItem {
    let mut item = ArtifactItem::new(artifact_type, "x".into(), "https://registry/x".into());
    item.repository = Some(repository.into());
    item
}

/// A repository on another host is the row's own field, beside its ref, so
/// nothing restates it; only a registry that names no repository at all is
/// said, keeping the registry's release ref.
#[test]
fn only_a_registry_naming_no_repository_warns() {
    let mut row = item(ArtifactType::Go, "https://go.googlesource.com/text");
    row.source_ref = Some("6c97a165".into());
    assert_eq!(super::unknown_source_warning(&row), None);
    row.repository = None;
    let warning = super::unknown_source_warning(&row).expect("no repository");
    assert!(!warning.contains("no release ref"), "{warning}");
    assert!(warning.contains("no source repository"), "{warning}");
}

/// A versioned row whose source resolves to the default branch (a
/// monorepo package without a release ref) says that branch may hold a newer
/// version, and with a publish day names the history call that finds the
/// version's commit; a redirect beside it is said too. A row at a release
/// ref, or a discovery row, does not warn.
#[test]
fn a_default_branch_source_says_it_may_be_a_newer_version() {
    let mut row = item(
        ArtifactType::Npm,
        "https://github.com/DefinitelyTyped/DefinitelyTyped",
    );
    row.package_name = "@types/node".into();
    row.version = Some("20.19.43".into());
    row.repository_directory = Some("types/node".into());
    label_release_source(&mut row, true);
    assert_eq!(row.verification, Some("defaultBranch"));
    assert_eq!(
        source_warning(&row).as_deref(),
        Some(
            "@types/node 20.19.43: no release ref names this version, so the source on the default branch may be a newer version."
        )
    );
    let mut dated = row.clone();
    dated.published_at = Some("2026-05-05".into());
    let warning = source_warning(&dated).expect("warns");
    assert!(
        !warning.contains("ghSearchHistory")
            && warning.contains("Check commits")
            && warning.contains("types/node up to 2026-05-05"),
        "{warning}"
    );
    assert!(super::release_commit_lead(&dated).is_some());
    assert!(
        super::release_commit_lead(&row).is_none(),
        "no day bounds it"
    );
    let mut moved = row.clone();
    moved.repository_status = Some(crate::artifact::RepositoryStatus::Moved);
    moved.successor_repository = Some("DefinitelyTyped/types".into());
    assert_eq!(
        source_warning(&moved).as_deref(),
        Some(
            "@types/node 20.19.43: GitHub redirects DefinitelyTyped/DefinitelyTyped to DefinitelyTyped/types; the source on the default branch may be a newer version."
        )
    );
    let mut pinned = row.clone();
    pinned.source_ref = Some("abc".into());
    label_release_source(&mut pinned, true);
    assert_eq!(source_warning(&pinned), None);
    let mut discovery = row.clone();
    label_release_source(&mut discovery, false);
    assert_eq!(source_warning(&discovery), None);
}

/// A declared tag pinned because no tag names the version is the registry's
/// claim (`registryRef`), and the warning names it.
#[test]
fn a_declared_tag_pin_is_a_registry_ref_and_names_the_tag() {
    let mut row = item(
        ArtifactType::Maven,
        "https://github.com/apache/logging-log4j2",
    );
    row.package_name = "org.apache.logging.log4j:log4j-core".into();
    row.version = Some("2.14.1".into());
    row.source_ref = Some("log4j-2.14.1-rc1".into());
    row.declared_ref = true;
    label_release_source(&mut row, true);
    assert_eq!(row.verification, Some("registryRef"));
    assert_eq!(
        source_warning(&row).as_deref(),
        Some(
            "org.apache.logging.log4j:log4j-core 2.14.1: no tag names this version; ref log4j-2.14.1-rc1 is the tag its metadata declares, unchecked against the release."
        )
    );
}

/// A tag list that could not be read scopes the "no tag" claim to the
/// shapes checked and names why, on a declared pin and on a default-branch
/// row alike.
#[test]
fn an_unread_tag_list_scopes_the_no_tag_claim_and_names_its_cause() {
    let mut row = item(
        ArtifactType::Maven,
        "https://github.com/apache/logging-log4j2",
    );
    row.package_name = "org.apache.logging.log4j:log4j-core".into();
    row.version = Some("2.14.1".into());
    row.source_ref = Some("log4j-2.14.1-rc1".into());
    row.declared_ref = true;
    row.tag_absence = Some(TagAbsence::ListUnread(
        "GitHub's rate limit stopped it".into(),
    ));
    label_release_source(&mut row, true);
    assert_eq!(
        source_warning(&row).as_deref(),
        Some(
            "org.apache.logging.log4j:log4j-core 2.14.1: no tag of the shapes checked names this version; its tag list could not be read (GitHub's rate limit stopped it), so a tag may still name it; ref log4j-2.14.1-rc1 is the tag its metadata declares, unchecked against the release."
        )
    );
    let mut unpinned = item(ArtifactType::Npm, "https://github.com/o/r");
    unpinned.version = Some("1.0.0".into());
    unpinned.tag_absence = Some(TagAbsence::ListUnread(
        "GitHub's rate limit stopped it".into(),
    ));
    label_release_source(&mut unpinned, true);
    assert_eq!(
        source_warning(&unpinned).as_deref(),
        Some(
            "x 1.0.0: the registry names no release ref, and no tag of the shapes checked names this version; its tag list could not be read (GitHub's rate limit stopped it), so a tag may still name it; the source on the default branch may be a newer version."
        )
    );
    // No shape could be checked: none is claimed checked.
    unpinned.tag_absence = Some(TagAbsence::Unchecked(
        "GitHub's rate limit stopped it".into(),
    ));
    assert_eq!(
        source_warning(&unpinned).as_deref(),
        Some(
            "x 1.0.0: the registry names no release ref, and no tag could be checked on GitHub (GitHub's rate limit stopped it), so a tag may name this version; the source on the default branch may be a newer version."
        )
    );
    // Only another package's tags name it.
    unpinned.tag_absence = Some(TagAbsence::OtherPackagesOnly(vec![
        "a@1.0.0".into(),
        "b-v1.0.0".into(),
    ]));
    assert_eq!(
        source_warning(&unpinned).as_deref(),
        Some(
            "x 1.0.0: the registry names no release ref, and only tags of other packages (a@1.0.0, b-v1.0.0) name this version; the source on the default branch may be a newer version."
        )
    );
}

/// A moved repository's warning names where GitHub redirects it, when known,
/// and nothing more: the new name is what a citation needs.
#[test]
fn a_moved_repository_warning_names_the_redirect_target() {
    use crate::artifact::RepositoryStatus;
    let mut row = item(ArtifactType::Npm, "https://github.com/a/b");
    row.version = Some("1.0.0".into());
    row.source_ref = Some("abc".into());
    row.repository_status = Some(RepositoryStatus::Moved);
    label_release_source(&mut row, true);
    let unnamed = source_warning(&row).expect("warning");
    assert!(
        unnamed.contains("redirects a/b to another name"),
        "{unnamed}"
    );
    row.successor_repository = Some("c/d".into());
    assert_eq!(
        source_warning(&row).as_deref(),
        Some("x 1.0.0: GitHub redirects a/b to c/d.")
    );
}

/// A moved repository whose release tag names another commit than the
/// registry's states both: the redirect never hides the differing tag
/// (react 18.2.0).
#[test]
fn a_moved_repository_still_names_a_release_tag_at_another_commit() {
    use crate::artifact::{ReleaseTag, RepositoryStatus};
    let mut row = item(ArtifactType::Npm, "https://github.com/a/b");
    row.version = Some("1.0.0".into());
    row.source_ref = Some("abc".into());
    row.tag_differs = Some(ReleaseTag {
        tag: "v1.0.0".into(),
        commit: "def".into(),
    });
    let still = source_warning(&row).expect("warning");
    row.repository_status = Some(RepositoryStatus::Moved);
    row.successor_repository = Some("c/d".into());
    label_release_source(&mut row, true);
    assert_eq!(row.verification, Some("registryRef"));
    let warning = source_warning(&row).expect("warning");
    assert!(warning.contains("redirects a/b to c/d"), "{warning}");
    let differs = still
        .trim_end_matches('.')
        .rsplit(": ")
        .next()
        .expect("reason");
    assert!(warning.contains(differs), "{warning} lacks {differs}");
}

/// The row is the one source of the label; a discovery row
/// without a ref gets none, and a rubygems tag URL is a registry ref.
#[test]
fn the_row_states_its_release_source_and_label() {
    let mut row = item(ArtifactType::Npm, "https://github.com/o/r");
    row.source_ref = Some("abc".into());
    label_release_source(&mut row, true);
    let encoded = serde_json::to_value(&row).expect("row");
    assert_eq!(encoded["ref"], "abc");
    assert!(encoded.get("sourceRef").is_none(), "{encoded}");
    assert_eq!(encoded["verification"], "registryRef");
    let mut discovery = item(ArtifactType::Npm, "https://github.com/o/r");
    label_release_source(&mut discovery, false);
    assert!(
        serde_json::to_value(&discovery)
            .expect("row")
            .get("verification")
            .is_none()
    );
    let mut gem = item(
        ArtifactType::Rubygems,
        "https://github.com/rails/rails/tree/v8.1.4",
    );
    gem.version = Some("8.1.4".into());
    label_release_source(&mut gem, true);
    assert_eq!(gem.source_ref.as_deref(), Some("v8.1.4"));
    assert_eq!(gem.verification, Some("registryRef"));
}

/// `dependencies` is always the declared list: an empty list
/// says the version declares none (evidence); unknown leaves it out.
#[test]
fn dependencies_are_one_list_shape() {
    let mut row = item(ArtifactType::Npm, "https://github.com/o/r");
    row.dependencies = Some(vec!["a@1".into(), "b@2".into()]);
    let encoded = serde_json::to_value(&row).expect("row");
    assert_eq!(encoded["dependencies"], json_fixture(r#"["a@1", "b@2"]"#));
    assert!(encoded.get("dependencyList").is_none(), "{encoded}");
    let mut none = item(ArtifactType::Npm, "https://github.com/o/r");
    none.dependencies = Some(Vec::new());
    assert_eq!(
        serde_json::to_value(&none).expect("row")["dependencies"],
        json!([])
    );
    none.dependencies = None;
    assert!(
        serde_json::to_value(&none)
            .expect("row")
            .get("dependencies")
            .is_none()
    );
}

/// `peerDependencies` is one list shape: the declared `name@range`
/// list, absent when there is none to show.
#[test]
fn peer_dependencies_are_one_list_shape() {
    let mut row = item(ArtifactType::Npm, "https://github.com/o/r");
    row.peer_dependencies = Some(vec!["react@^19".into()]);
    assert_eq!(
        serde_json::to_value(&row).expect("row")["peerDependencies"],
        json_fixture(r#"["react@^19"]"#)
    );
    row.peer_dependencies = None;
    assert!(
        serde_json::to_value(&row)
            .expect("row")
            .get("peerDependencies")
            .is_none()
    );
}

/// Module-authored retraction text reaches the same response gate as every
/// other result: credentials are hidden and the reason's words remain.
#[test]
fn a_retraction_reason_is_redacted_at_the_response_boundary() {
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let mut row = item(ArtifactType::Go, "https://github.com/o/m");
    row.version = Some("v1.2.3".into());
    row.retraction = Some(Retraction {
        reason: Some(format!("leaked GITHUB_TOKEN={token}.")),
    });
    let warning = retraction_warning(&row).expect("warning");
    let response = octocode_runtime_base::response::rows::seal(
        octocode_runtime_base::id::ToolId::ArtifactSearch,
        vec![octocode_runtime_base::response::rows::result_row(
            0,
            json!({"warnings": [warning]}),
            None,
        )],
        &octocode_runtime_base::security::JudgedLeaves::default(),
        &octocode_runtime_base::security::Admitted::default(),
        &octocode_runtime_base::security::ContentSecurity::new(),
        octocode_runtime_base::security::Pii::default(),
        || Ok::<_, std::convert::Infallible>(()),
    )
    .unwrap();
    let warning = response["results"][0]["data"]["warnings"][0]
        .as_str()
        .unwrap();
    assert!(
        !warning.contains(&token) && warning.contains("[REDACTED-"),
        "{warning}"
    );
    row.retraction = Some(Retraction {
        reason: Some("published by mistake".into()),
    });
    let warning = retraction_warning(&row).expect("warning");
    assert!(
        warning.ends_with("go.mod: published by mistake."),
        "{warning}"
    );
}
