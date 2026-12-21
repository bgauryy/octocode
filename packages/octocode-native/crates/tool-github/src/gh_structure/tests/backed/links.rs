//! The symlinks of a materialized selection: one whose target the copy holds
//! is a link there, any other is named in `location.skipped` with its target,
//! and no link leads out of the snapshot.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use octocode_test_support::mock_http::GitRepository;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use wiremock::MockServer;

/// One materialize of `a/b` with `fields`: its row and the local copy.
async fn materialize(server: &MockServer, home: &Path, fields: Value) -> (Value, PathBuf) {
    let mut query =
        json!({"operation":"tree", "owner":"a", "repo":"b", "ref":SHA, "materialize":true});
    for (key, value) in fields.as_object().expect("fields") {
        query[key] = value.clone();
    }
    let row = run_at(server, query, home).await.expect("materialize").data;
    let local = PathBuf::from(row["location"]["path"].as_str().expect("local copy"));
    (row, local)
}

fn skipped(row: &Value) -> Vec<&str> {
    row["location"]["skipped"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| entry.as_str().expect("a skipped path"))
        .collect()
}

/// The one `skipped` entry of the link at `path`.
fn named<'a>(row: &'a Value, path: &str) -> &'a str {
    let entries = skipped(row)
        .into_iter()
        .filter(|entry| entry.split(" (").next() == Some(path))
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 1, "{path} is named once: {row}");
    entries[0]
}

fn links_under(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("folder").flatten() {
            let kind = entry.file_type().expect("type");
            if kind.is_symlink() {
                found.push(entry.path());
            } else if kind.is_dir() {
                pending.push(entry.path());
            }
        }
    }
    found
}

/// `a/b` at [`SHA`] holding `files` and `links`, each link's blob answered as
/// GitHub answers it without a raw media type.
async fn serve(files: &[(&str, &str)], links: &[(&str, &str)]) -> MockServer {
    let server = MockServer::builder().start().await;
    mount(&server, files, links).await;
    for (link, target) in links {
        let blob = json!({"encoding":"base64", "content":STANDARD.encode(target)});
        wiremock::Mock::given(wiremock::matchers::path(format!(
            "/api/v3/repos/a/b/git/blobs/{}",
            GitRepository::blob_sha(link)
        )))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(blob))
        .with_priority(1)
        .mount(&server)
        .await;
    }
    server
}

async fn mount(server: &MockServer, files: &[(&str, &str)], links: &[(&str, &str)]) {
    let repository = files
        .iter()
        .fold(GitRepository::new(), |all, (path, text)| {
            all.file(path, text)
        });
    let repository = links
        .iter()
        .fold(repository, |all, (path, target)| all.link(path, target));
    repository.mount(server, "a", "b", SHA).await;
}

/// A repository whose links lead to files and folders of the same commit:
/// directly, through another link, through a linked folder, and up from a
/// folder of their own.
const FILES: [(&str, &str); 2] = [
    ("build/root/Makefile", "KUBE_GOFLAGS := -v\n"),
    ("log/v1.md", "# v1\n"),
];
const LINKS: [(&str, &str); 5] = [
    ("Makefile", "build/root/Makefile"),
    ("log/latest.md", "./v1.md"),
    ("CHANGELOG.md", "log/latest.md"),
    ("history", "log"),
    ("docs/changes.md", "../history/../history/v1.md"),
];

#[cfg(unix)]
#[tokio::test]
async fn a_link_whose_target_is_written_is_a_link_in_the_copy() {
    let server = serve(&FILES, &LINKS).await;
    let home = octocode_runtime_base::test_support::Fixture::new();
    let (row, local) = materialize(&server, &home.0, json!({})).await;

    for (link, target) in [
        ("Makefile", "build/root/Makefile"),
        ("log/latest.md", "log/v1.md"),
        ("CHANGELOG.md", "log/v1.md"),
        ("history/v1.md", "log/v1.md"),
        ("docs/changes.md", "log/v1.md"),
    ] {
        assert_eq!(
            local.join(link).canonicalize().expect(link),
            local.join(target).canonicalize().expect(target),
            "{row}"
        );
    }
    assert_eq!(links_under(&local).len(), 5, "{row}");
    assert!(skipped(&row).is_empty(), "{row}");
    assert_eq!(row["location"]["coverage"]["state"], "complete", "{row}");
    assert!(row.get("partialReasons").is_none(), "{row}");
}

/// A link whose target the selection leaves out is text the copy lacks: a
/// search of the copy must not prove it absent.
#[tokio::test]
async fn a_link_whose_target_is_not_selected_is_named_with_it_and_leaves_the_row_partial() {
    let server = serve(&FILES, &LINKS).await;
    for fields in [
        json!({"maxDepth":1}),
        json!({"include":["/Makefile", "/CHANGELOG.md"]}),
    ] {
        let home = octocode_runtime_base::test_support::Fixture::new();
        let (row, local) = materialize(&server, &home.0, fields).await;
        assert!(
            named(&row, "Makefile").contains("build/root/Makefile"),
            "{row}"
        );
        assert!(
            named(&row, "CHANGELOG.md").contains("log/latest.md"),
            "{row}"
        );
        assert!(links_under(&local).is_empty(), "{row}");
        assert!(
            row["partialReasons"]
                .as_array()
                .is_some_and(|reasons| reasons.contains(&json!("materializeIncomplete"))),
            "{row}"
        );
        assert_eq!(row["isPartial"], true, "{row}");
    }
}

/// A hostile repository's links: absolute, above the root, above it through a
/// chain or through a linked folder, in a circle, into `.git`, and to a file
/// the path policy withholds. None is written, each is named, and nothing in
/// the copy leads out of it.
#[tokio::test]
async fn no_link_leads_out_of_the_snapshot() {
    let refused = [
        ("absolute", "/etc/hosts"),
        ("above", "../outside.txt"),
        ("deep/far", "../../outside.txt"),
        ("chain", "above"),
        ("through", "folder/../../../outside.txt"),
        ("one", "two"),
        ("two", "one"),
        ("self", "self"),
        ("config", ".git/config"),
        ("secret", ".env"),
        ("past-file", "deep/er/a.txt/.."),
    ];
    let mut links = vec![("folder", "deep/er"), ("inside", "folder/../er/a.txt")];
    links.extend(refused);
    let server = serve(&[("deep/er/a.txt", "a\n"), (".env", "FAKE=fake\n")], &links).await;
    let home = octocode_runtime_base::test_support::Fixture::new();
    // What an escaping link would reach.
    let (_, local) = materialize(&server, &home.0, json!({"include":["deep/er/*"]})).await;
    std::fs::write(local.parent().expect("parent").join("outside.txt"), "out").expect("outside");
    let (row, local) = materialize(&server, &home.0, json!({})).await;

    for (link, target) in refused {
        assert!(named(&row, link).contains(target), "{link}: {row}");
        assert!(
            std::fs::symlink_metadata(local.join(link)).is_err(),
            "{link} is written"
        );
    }
    let root = local.canonicalize().expect("root");
    for link in links_under(&local) {
        let reached = link.canonicalize().expect("a written link resolves");
        assert!(
            reached.starts_with(&root),
            "{} leads to {}",
            link.display(),
            reached.display()
        );
    }
    #[cfg(unix)]
    assert_eq!(
        std::fs::read_to_string(local.join("inside")).expect("a link inside"),
        "a\n"
    );
}

/// The snapshot keeps each link's text: a repeat asks GitHub for none again,
/// and restores a link that was changed on disk.
#[cfg(unix)]
#[tokio::test]
async fn a_repeat_restores_links_without_reading_them_again() {
    let server = serve(&FILES, &LINKS).await;
    let home = octocode_runtime_base::test_support::Fixture::new();
    let (_, local) = materialize(&server, &home.0, json!({})).await;
    let blobs = |requests: Vec<wiremock::Request>| {
        requests
            .iter()
            .filter(|request| request.url.path().contains("/git/blobs/"))
            .count()
    };
    let first = blobs(server.received_requests().await.expect("recorded"));
    assert!(first > 0, "the link texts are read");

    let link = local.join("Makefile");
    std::fs::remove_file(&link).expect("a link");
    std::os::unix::fs::symlink("/etc/hosts", &link).expect("another link");
    let (row, _) = materialize(&server, &home.0, json!({})).await;
    assert_eq!(
        std::fs::read_to_string(&link).expect("restored"),
        "KUBE_GOFLAGS := -v\n"
    );
    assert_eq!(
        blobs(server.received_requests().await.expect("recorded")),
        first,
        "{row}"
    );
}

/// A link whose text GitHub did not serve is named without a target, and the
/// row offers the materialize again.
#[tokio::test]
async fn an_unread_link_is_named_and_offered_again() {
    let server = MockServer::builder().start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path_regex("/git/blobs/"))
        .respond_with(wiremock::ResponseTemplate::new(500))
        .with_priority(1)
        .mount(&server)
        .await;
    mount(&server, &FILES, &LINKS).await;
    let home = octocode_runtime_base::test_support::Fixture::new();
    let (row, local) = materialize(&server, &home.0, json!({})).await;
    assert_eq!(named(&row, "Makefile"), "Makefile (link)", "{row}");
    assert!(links_under(&local).is_empty(), "{row}");
    assert_eq!(row["isPartial"], true, "{row}");
    assert!(row["next"]["continueMaterialize"].is_object(), "{row}");
}

/// A link named like a credential file is withheld with the files named so:
/// neither its text nor its target is asked for.
#[tokio::test]
async fn a_credential_named_link_is_withheld_unread() {
    let server = serve(&[("sample.txt", "x\n")], &[(".env", "sample.txt")]).await;
    let home = octocode_runtime_base::test_support::Fixture::new();
    let (row, local) = materialize(&server, &home.0, json!({})).await;
    assert_eq!(skipped(&row), [".env"], "{row}");
    assert!(
        std::fs::symlink_metadata(local.join(".env")).is_err(),
        "{row}"
    );
    assert!(
        server
            .received_requests()
            .await
            .expect("recorded")
            .iter()
            .all(|request| !request.url.path().contains("/git/blobs/")),
        "{row}"
    );
}
