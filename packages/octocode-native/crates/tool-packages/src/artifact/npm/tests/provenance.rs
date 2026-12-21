//! Provenance attestations and path-scoped registry credentials.
use super::{
    COMMIT, INSTALL, JSON, TARBALL, bundle, lookup, manifest, npmrc_registry, requests, routes,
    sha512,
};
use crate::artifact::ArtifactItem;
use crate::artifact::http::RegistryClient;
use crate::artifact::npm::exact;
use crate::artifact::npm::provenance::attested_commit;
use crate::artifact::npm::search::search;
use crate::artifact::query::artifact_query;
use crate::artifact::test_http::test_budget;
use octocode_contract_types::{ArtifactType, ErrorCode};
use octocode_test_support::json_fixture;
use serde_json::json;

#[tokio::test]
async fn npm_provenance_pins_the_attested_commit_only_when_bound() {
    let good = routes(vec![
        ("/zod/4.6.5", JSON, manifest("4.6.5", true)),
        (
            "/-/npm/v1/attestations/zod@4.6.5",
            JSON,
            bundle(
                "4.6.5",
                "https://github.com/colinhacks/zod",
                &sha512(TARBALL),
            ),
        ),
    ]);
    let page = lookup(
        &good,
        json_fixture(
            r#"{
                "operation": "resolve",
                "packageName": "zod",
                "version": "4.6.5"
            }"#,
        ),
    )
    .await
    .expect("attested");
    let item = &page.artifacts[0];
    assert_eq!(item.source_ref.as_deref(), Some(COMMIT));
    assert!(item.source_attested);
    assert_eq!(
        json!(item)["verificationUrl"],
        "https://registry.npmjs.org/-/npm/v1/attestations/zod@4.6.5"
    );

    for (repo, digest) in [
        ("https://github.com/evil/zod", sha512(TARBALL)),
        (
            "https://github.com/colinhacks/zod",
            sha512(b"other tarball"),
        ),
    ] {
        let spoofed = routes(vec![
            ("/zod/4.6.5", JSON, manifest("4.6.5", true)),
            (
                "/-/npm/v1/attestations/zod@4.6.5",
                JSON,
                bundle("4.6.5", repo, &digest),
            ),
        ]);
        let page = lookup(
            &spoofed,
            json_fixture(
                r#"{
                    "operation": "resolve",
                    "packageName": "zod",
                    "version": "4.6.5"
                }"#,
            ),
        )
        .await
        .expect("unbound attestation");
        let item = &page.artifacts[0];
        assert!(!item.source_attested, "{repo}");
        assert_eq!(
            json!(item)["verificationUrl"],
            "https://registry.npmjs.org/zod/4.6.5"
        );
        assert_eq!(
            item.source_ref.as_deref(),
            Some("aaaaaaa1"),
            "gitHead lead stays"
        );
    }
}

/// B222: an attestation bundle that cannot be read keeps the unverified
/// `gitHead` lead and says the source ref is not attested, instead of looking
/// like a package without provenance. A cancelled read fails the lookup.
#[tokio::test]
async fn an_unread_attestation_is_disclosed_and_keeps_the_git_head_lead() {
    const BUNDLE: &str = "/-/npm/v1/attestations/zod@4.6.5";
    let resolve = json_fixture(
        r#"{
            "operation": "resolve",
            "packageName": "zod",
            "version": "4.6.5"
        }"#,
    );
    let failing =
        routes(vec![("/zod/4.6.5", JSON, manifest("4.6.5", true))]).status(BUNDLE, 503, json!({}));
    let page = lookup(&failing, resolve.clone())
        .await
        .expect("an unread attestation keeps the row");
    let item = &page.artifacts[0];
    assert!(!item.source_attested);
    assert_eq!(item.source_ref.as_deref(), Some("aaaaaaa1"));
    assert!(
        item.disclosures
            .iter()
            .any(|said| said.contains("zod 4.6.5")
                && said.contains("provenance")
                && said.contains("not attested")),
        "{:?}",
        item.disclosures
    );
    let cancelled = routes(vec![("/zod/4.6.5", JSON, manifest("4.6.5", true))])
        .fails(BUNDLE, ErrorCode::Cancelled);
    let error = lookup(&cancelled, resolve)
        .await
        .expect_err("a cancelled attestation read fails the lookup");
    assert_eq!(error.code, ErrorCode::Cancelled);
}

#[tokio::test]
async fn attestation_requests_keep_fake_credentials_on_the_registry_origin() {
    for (url, allowed) in [
        ("https://registry.npmjs.org:444/attestation", false),
        ("https://fake:secret@registry.npmjs.org/attestation", false),
        ("https://registry.npmjs.org:443/attestation", true),
    ] {
        let http = routes(vec![(
            "/attestation",
            JSON,
            bundle(
                "4.6.5",
                "https://github.com/colinhacks/zod",
                &sha512(TARBALL),
            ),
        )]);
        let budget = test_budget();
        let client = RegistryClient::new(&http, &budget);
        let registry = npmrc_registry(
            "https://registry.npmjs.org/",
            "//registry.npmjs.org/:_authToken=fake-test-token",
        );
        let mut item =
            ArtifactItem::new(ArtifactType::Npm, "zod".into(), registry.base.to_string());
        item.repository = Some("https://github.com/colinhacks/zod".into());
        let mut row = manifest("4.6.5", true);
        row["dist"]["attestations"]["url"] = json!(url);
        let commit = attested_commit(
            &item,
            "4.6.5",
            row.as_object().expect("manifest"),
            &registry,
            &client,
            None,
        )
        .await
        .expect("no read failure");
        let requests = requests(&http);
        if allowed {
            assert_eq!(commit.as_deref(), Some(COMMIT));
            assert_eq!(requests.len(), 1);
            assert_eq!(
                requests[0],
                ("https://registry.npmjs.org/attestation".into(), true)
            );
        } else {
            assert!(
                requests.is_empty(),
                "off-origin or userinfo URL reached authenticated transport: {url}"
            );
            assert!(commit.is_none());
        }
    }
}

#[tokio::test]
async fn npm_path_scoped_credentials_do_not_reach_sibling_attestations() {
    for (scope, target, authenticated) in [
        ("/api/npm/", "/api/npm/attestation", true),
        ("/api/npm/", "/other-service/attestation", false),
        ("/api/npm/", "/api/npm-extra/attestation", false),
        ("/", "/other-service/attestation", true),
    ] {
        let http = routes(vec![(
            target,
            JSON,
            bundle(
                "4.6.5",
                "https://github.com/colinhacks/zod",
                &sha512(TARBALL),
            ),
        )]);
        let budget = test_budget();
        let client = RegistryClient::new(&http, &budget);
        let registry = npmrc_registry(
            "https://registry.npmjs.org/api/npm/",
            &format!("//registry.npmjs.org{scope}:_authToken=fake-path-test-token"),
        );
        assert!(registry.authorization.is_some());
        let mut item =
            ArtifactItem::new(ArtifactType::Npm, "zod".into(), registry.base.to_string());
        item.repository = Some("https://github.com/colinhacks/zod".into());
        let mut row = manifest("4.6.5", true);
        let url = format!("https://registry.npmjs.org{target}");
        row["dist"]["attestations"]["url"] = json!(url);
        let commit = attested_commit(
            &item,
            "4.6.5",
            row.as_object().expect("manifest"),
            &registry,
            &client,
            None,
        )
        .await
        .expect("no read failure");
        assert_eq!(
            commit.as_deref(),
            Some(COMMIT),
            "anonymous optional attestations remain usable"
        );
        assert_eq!(
            requests(&http),
            [(url, authenticated)],
            "credential scope {scope}, target {target}"
        );
    }
}

#[tokio::test]
async fn npm_path_scoped_credentials_authorize_metadata_requests() {
    let http = routes(vec![
        (
            "/api/npm/zod",
            INSTALL,
            json_fixture(
                r#"{
                    "name": "zod",
                    "dist-tags": {"latest": "4.6.5"},
                    "versions": {"4.6.5": {}}
                }"#,
            ),
        ),
        ("/api/npm/zod/4.6.5", JSON, manifest("4.6.5", false)),
        (
            "/api/npm/-/v1/search",
            JSON,
            json_fixture(r#"{"objects": [], "total": 0}"#),
        ),
    ]);
    let budget = test_budget();
    let client = RegistryClient::new(&http, &budget);
    let registry = npmrc_registry(
        "https://registry.npmjs.org/api/npm/",
        "//registry.npmjs.org/api/npm/:_authToken=fake-metadata-token",
    );
    exact("zod", Some("^4"), &registry, &client, None)
        .await
        .expect("packument and manifest");
    let query = artifact_query(
        json_fixture(
            r#"{
                "operation": "search",
                "ecosystem": "npm",
                "keywords": ["schema"]
            }"#,
        ),
        None,
    );
    search(&query, &Default::default(), &registry, &client, None)
        .await
        .expect("discovery");
    let requests = requests(&http);
    assert_eq!(requests.len(), 3);
    assert!(
        requests
            .iter()
            .all(|(url, auth)| url.starts_with("https://registry.npmjs.org/api/npm/") && *auth),
        "{requests:?}"
    );
}

#[test]
fn scoped_verification_url_requires_the_public_version_bound_record() {
    use crate::artifact::npm::{manifest_row, verification_url};
    let public = super::test_registry("https://registry.npmjs.org/");
    let private = super::test_registry("https://registry.npmjs.org/private/");
    let mut row = manifest("4.6.5", true);
    row["name"] = json!("@scope/zod");
    let expected = "https://registry.npmjs.org/-/npm/v1/attestations/@scope%2Fzod@4.6.5";
    row["dist"]["attestations"]["url"] = json!(expected.replace("%2F", "%2f"));
    let (mut artifact, version) =
        manifest_row("@scope/zod", row.as_object().unwrap(), &public).unwrap();
    artifact.source_attested = true;
    artifact.source_ref = Some(COMMIT.into());
    let cite = |registry, body: &serde_json::Value| {
        verification_url(
            &artifact,
            registry,
            "@scope%2Fzod",
            &version,
            body.as_object().unwrap(),
        )
    };
    assert_eq!(cite(&public, &row).as_deref(), Some(expected));
    assert_eq!(cite(&private, &row), None);
    for unsafe_url in [
        format!("{expected}?token=secret"),
        expected.replace("https://", "https://user:pass@"),
        expected.replace("4.6.5", "latest"),
        expected.replace("registry.npmjs.org", "other.example"),
    ] {
        row["dist"]["attestations"]["url"] = json!(unsafe_url);
        assert_eq!(cite(&public, &row), None);
    }
}
