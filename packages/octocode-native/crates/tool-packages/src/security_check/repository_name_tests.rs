//! A package that is a repository (a GitHub Action, a Swift package): however
//! its name is written, the advisories are the repository's, and a name no
//! source could match never reads as clean.
use super::*;
use crate::security_check::github_double::Double;
use crate::test_spelling::runs_as_sent;
use octocode_runtime_base::test_support::assert_row_contract;

const ACTION: &str = "Azure/setup-kubectl";
const SWIFT: &str = "github.com/vapor/vapor";
const ADVISORY: &str = "GHSA-aaaa-bbbb-cccc";

fn record(ecosystem: &str, name: &str) -> Value {
    json!({"id": ADVISORY, "affected": [{
        "package": {"ecosystem": ecosystem, "name": name},
        "versions": ["2.0.0"],
        "ranges": [{"type": "ECOSYSTEM", "events": [{"introduced": "0"}, {"fixed": "3"}]}]}]})
}

/// OSV holding one advisory of the action and one of the Swift package.
fn osv() -> RouteHttp {
    let mut swift = record("SwiftURL", SWIFT);
    swift["id"] = json!("GHSA-dddd-eeee-ffff");
    RouteHttp::new().osv_records(vec![record("GitHub Actions", ACTION), swift])
}

fn at(owner: &str, name: &str) -> RepoRead {
    RepoRead::Found(RepoFacts {
        owner: owner.into(),
        name: name.into(),
        ..RepoFacts::default()
    })
}

fn package(ecosystem: &str, name: &str, version: Option<&str>) -> Value {
    let mut row = json!({"operation": "package", "ecosystem": ecosystem, "packageName": name});
    if let Some(version) = version {
        row["version"] = json!(version);
    }
    row
}

/// Every way a workflow, a manifest or a browser writes the repository finds
/// its advisories, and the row names the package as the sources do. The host
/// and the path of a page are no part of a name, and GitHub is not asked: OSV
/// lists the name as written.
#[tokio::test]
async fn every_spelling_of_a_repository_finds_its_advisories() {
    for (ecosystem, written, version, named) in [
        (
            "GitHub Actions",
            "Azure/setup-kubectl",
            Some("v2.0.0"),
            ACTION,
        ),
        (
            "GitHub Actions",
            "Azure/setup-kubectl/sub/dir",
            Some("v2.0.0"),
            ACTION,
        ),
        ("GitHub Actions", "Azure/setup-kubectl@v2.0.0", None, ACTION),
        (
            "GitHub Actions",
            "Azure/setup-kubectl/sub@v2.0.0",
            Some("2.0.0"),
            ACTION,
        ),
        (
            "GitHub Actions",
            "github.com/Azure/setup-kubectl",
            Some("2.0.0"),
            ACTION,
        ),
        (
            "GitHub Actions",
            "https://github.com/Azure/setup-kubectl.git",
            Some("2.0.0"),
            ACTION,
        ),
        ("SwiftURL", "github.com/vapor/vapor", Some("2.0.0"), SWIFT),
        ("SwiftURL", "github.com/vapor/vapor@2.0.0", None, SWIFT),
        ("SwiftURL", "vapor/vapor", Some("2.0.0"), SWIFT),
        (
            "SwiftURL",
            "https://github.com/vapor/vapor.git",
            Some("2.0.0"),
            SWIFT,
        ),
        (
            "SwiftURL",
            "git@github.com:vapor/vapor.git",
            Some("2.0.0"),
            SWIFT,
        ),
    ] {
        let github = Double::repo(RepoRead::Missing);
        let data = answer_on_github(&osv(), &github, package(ecosystem, written, version))
            .await
            .unwrap_or_else(|error| panic!("{written}: {error:?}"));
        assert_eq!(data["affected"], true, "{written}: {data}");
        assert_eq!(data["packageName"], named, "{written}: {data}");
        assert!(github.repos_asked().is_empty(), "{written}");
        assert_row_contract(ToolId::SecurityCheck, &data);
    }
    for purl in [
        "pkg:githubactions/Azure/setup-kubectl/sub@v2.0.0",
        "pkg:swift/github.com/vapor/vapor@2.0.0",
    ] {
        let github = Double::repo(RepoRead::Missing);
        let data = answer_on_github(&osv(), &github, json!({"operation": "url", "url": purl}))
            .await
            .expect("row");
        assert_eq!(data["affected"], true, "{purl}: {data}");
    }
}

/// OSV and GitHub's database match a name's letter case, and only GitHub knows
/// the repository's own: where OSV lists none under the name as written, its
/// spelling is read there, and the advisories filed under it are the row's. A
/// renamed repository is read the same way.
#[tokio::test]
async fn the_repositorys_own_spelling_decides() {
    for (ecosystem, written, repo, named) in [
        (
            "GitHub Actions",
            "azure/setup-kubectl",
            at("Azure", "setup-kubectl"),
            ACTION,
        ),
        (
            "GitHub Actions",
            "azure/setup-kubectl/sub",
            at("Azure", "setup-kubectl"),
            ACTION,
        ),
        (
            "SwiftURL",
            "github.com/Vapor/Vapor",
            at("vapor", "vapor"),
            SWIFT,
        ),
        (
            "GitHub Actions",
            "old/name",
            match at("Azure", "setup-kubectl") {
                RepoRead::Found(facts) => RepoRead::Moved(facts),
                other => other,
            },
            ACTION,
        ),
    ] {
        let github = Double::repo(repo);
        let data = answer_on_github(&osv(), &github, package(ecosystem, written, Some("2.0.0")))
            .await
            .unwrap_or_else(|error| panic!("{written}: {error:?}"));
        assert_eq!(data["affected"], true, "{written}: {data}");
        assert_eq!(data["packageName"], named, "{written}: {data}");
        assert_eq!(github.repos_asked().len(), 1, "{written}");
        // GitHub's database is asked under the spelling that matched.
        let (_, affects, _) = github.global_asked().last().cloned().expect("asked");
        assert_eq!(affects, format!("{named}@2.0.0"), "{written}");
    }
}

/// None known is claimed only of a name a source has: OSV lists it, or GitHub
/// has the repository under that spelling. A name GitHub lacks is a failed
/// lookup, and one that could not be read has no verdict, names GitHub as the
/// failed source and is partial, in both views.
#[tokio::test]
async fn none_known_is_never_said_of_a_name_nothing_matched() {
    let clean = answer_on_github(
        &osv(),
        &Double::repo(at("actions", "checkout")),
        package("GitHub Actions", "actions/checkout", Some("v4.1.0")),
    )
    .await
    .expect("row");
    assert_eq!(clean["affected"], false, "{clean}");
    assert!(
        !clean["warnings"].to_string().contains("misspelt"),
        "{clean}"
    );
    let listed = Double::repo(RepoRead::Missing);
    let fixed = answer_on_github(
        &osv(),
        &listed,
        package("GitHub Actions", ACTION, Some("3.0.0")),
    )
    .await
    .expect("row");
    assert_eq!(fixed["affected"], false, "{fixed}");
    assert!(listed.repos_asked().is_empty(), "OSV lists the name");

    for version in [Some("v4.1.0"), Some("v4"), None] {
        let row = package("GitHub Actions", "actions/chekout", version);
        let missing = answer_on_github(&osv(), &Double::repo(RepoRead::Missing), row.clone())
            .await
            .expect_err("no such repository");
        assert_eq!(missing.code, ErrorCode::NotFound, "{}", missing.message);
        for view in ["details", "summary"] {
            let mut row = row.clone();
            row["view"] = json!(view);
            let refused = Double::repo(RepoRead::Failed(RepoFailure {
                code: ErrorCode::RateLimited,
                why: "GitHub rate limit reached; it resets at noon.".into(),
            }));
            let unread = answer_on_github(&osv(), &refused, row.clone())
                .await
                .expect("row");
            let unasked = answer(&osv(), row).await.expect("row");
            for data in [unread, unasked] {
                assert!(data.get("affected").is_none(), "{version:?}: {data}");
                assert_eq!(data["isPartial"], true, "{version:?}: {data}");
                let said = data["answer"].as_str().expect("answer");
                assert!(!said.contains("none known to"), "{version:?}: {said}");
                let github = data["sources"]
                    .as_array()
                    .expect("sources")
                    .iter()
                    .find(|entry| entry["source"] == "github")
                    .expect("a github entry");
                assert!(github["why"].is_string(), "{version:?}: {data}");
                assert_row_contract(ToolId::SecurityCheck, &data);
            }
        }
    }
}

/// A name that cannot be a repository of the ecosystem, and one that names
/// another version than `version` does, are refused with nothing sent: each
/// would read as none known.
#[tokio::test]
async fn a_name_that_is_no_repository_is_refused() {
    for (ecosystem, name, version) in [
        ("GitHub Actions", "./.github/actions/build", None),
        ("GitHub Actions", "docker://alpine", Some("3.8")),
        ("GitHub Actions", "checkout", Some("4.1.0")),
        ("GitHub Actions", "gitlab.com/o/r", Some("4.1.0")),
        (
            "GitHub Actions",
            "Azure/setup-kubectl@v2.0.0",
            Some("3.0.0"),
        ),
        ("SwiftURL", "vapor", Some("4.50.0")),
        ("SwiftURL", "github.com/vapor/vapor@4.50.0", Some("4.51.0")),
        ("Hex", "phoenix@1.4.0", Some("1.5.0")),
    ] {
        let http = osv();
        let error = answer(&http, package(ecosystem, name, version))
            .await
            .expect_err(name);
        assert_eq!(error.code, ErrorCode::InvalidInput, "{name}");
        assert!(http.seen().is_empty(), "{name}");
    }
}

/// `name@version` names both in an ecosystem no registry reads: OSV would
/// answer the whole text as a name, with nothing.
#[tokio::test]
async fn a_version_written_in_the_name_is_the_version() {
    let http =
        RouteHttp::new().osv_pages(vec![(200, json_fixture(r#"{"vulns": [{"id": "X-1"}]}"#))]);
    let data = answer(&http, package("Hex", "phoenix@1.4.0", None))
        .await
        .expect("row");
    let query = &http.osv_queries()[0];
    assert_eq!(query["package"]["name"], "phoenix", "{query}");
    assert_eq!(query["version"], "1.4.0", "{query}");
    assert_eq!(data["packageName"], "phoenix", "{data}");
}

/// A stopped walk reads on with the same name: the next row states the
/// action's path, so the records filed under it are asked again there.
#[tokio::test]
async fn a_stopped_walk_keeps_the_actions_path() {
    let page = json!({"results": [{"next_page_token": "t1", "vulns": []}, {}, {}]});
    let http = RouteHttp::new().osv_pages(vec![(200, page), (503, json!({}))]);
    let data = answer(
        &http,
        package("GitHub Actions", "Azure/setup-kubectl/sub", Some("v2.0.0")),
    )
    .await
    .expect("row");
    let next = &data["next"]["nextPage"]["input"]["queries"][0];
    assert_eq!(next["packageName"], "Azure/setup-kubectl/sub", "{data}");
    assert!(data.get("affected").is_none(), "{data}");
}

/// OSV keeps some records under an action's path inside its repository.
#[tokio::test]
async fn an_advisory_filed_under_the_actions_path_is_found() {
    for filed in [
        "super-linter/super-linter/slim",
        "https://github.com/super-linter/super-linter/slim",
    ] {
        let http = RouteHttp::new().osv_records(vec![record("GitHub Actions", filed)]);
        let data = answer_on_github(
            &http,
            &Double::repo(at("super-linter", "super-linter")),
            package(
                "GitHub Actions",
                "super-linter/super-linter/slim",
                Some("v2.0.0"),
            ),
        )
        .await
        .expect("row");
        assert_eq!(data["affected"], true, "{filed}: {data}");
        assert_eq!(data["advisories"][0]["id"], ADVISORY, "{filed}: {data}");
    }
}

/// A fix short of its patch (`3`, as OSV writes an action's) is a version of
/// the record: the upgrade is checked at it, and no advisory is said to stand
/// there. A record whose ranges cannot be compared is said to be just that.
#[tokio::test]
async fn an_upgrade_to_a_short_fix_is_checked_at_it() {
    let github = Double::repo(RepoRead::Missing);
    let data = answer_on_github(
        &osv(),
        &github,
        package("GitHub Actions", ACTION, Some("v2.0.0")),
    )
    .await
    .expect("row");
    assert_eq!(data["upgradeTo"], "v3", "{data}");
    assert!(!data.to_string().contains("still lists"), "{data}");

    let mut unreadable = record("GitHub Actions", ACTION);
    unreadable["affected"][0]["ranges"]
        .as_array_mut()
        .expect("ranges")
        .push(json!({"type": "ECOSYSTEM", "events": [{"introduced": "0"}, {"fixed": "nightly"}]}));
    let http = RouteHttp::new().osv_records(vec![unreadable]);
    let data = answer_on_github(
        &http,
        &github,
        package("GitHub Actions", ACTION, Some("v2.0.0")),
    )
    .await
    .expect("row");
    assert!(data.get("upgradeTo").is_none(), "{data}");
    let note = data["upgradeNote"].as_str().expect("note");
    assert!(
        !note.contains("still lists") && note.contains("could not be compared"),
        "{note}"
    );
}

/// A ref that is no one release ends with the call that resolves it: a whole
/// commit hash is checked as the commit, any other ref is read in the
/// repository's refs. Both run as offered, in both views.
#[tokio::test]
async fn a_ref_that_is_no_release_leads_to_the_call_that_reads_it() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    for view in ["summary", "details"] {
        for (version, tool) in [
            (sha, ToolId::SecurityCheck),
            ("v45", ToolId::GhStructure),
            ("v3.0", ToolId::GhStructure),
            ("main", ToolId::GhStructure),
            (">=2", ToolId::GhStructure),
        ] {
            let mut row = package("GitHub Actions", ACTION, Some(version));
            row["view"] = json!(view);
            let data = answer_on_github(&osv(), &Double::repo(RepoRead::Missing), row)
                .await
                .expect("row");
            let call = data["related"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|call| call["tool"] == tool.as_str())
                .unwrap_or_else(|| panic!("{version}: no {} call in {data}", tool.as_str()));
            runs_as_sent(tool.as_str(), &call["input"]);
            let query = &call["input"]["queries"][0];
            assert_eq!(query["owner"], "Azure", "{version}: {query}");
            assert_eq!(query["repo"], "setup-kubectl", "{version}: {query}");
            let asked = query["ref"].as_str().unwrap_or_default();
            if version == sha {
                assert_eq!(query["operation"], "commit", "{query}");
                assert_eq!(asked, sha);
            } else {
                assert_eq!(query["operation"], "refs", "{query}");
                assert_eq!(
                    asked.starts_with(version),
                    !version.starts_with('>'),
                    "{query}"
                );
            }
        }
    }
    // One exact version needs no such call.
    let data = answer_on_github(
        &osv(),
        &Double::repo(RepoRead::Missing),
        package("GitHub Actions", ACTION, Some("v2.0.0")),
    )
    .await
    .expect("row");
    assert!(data.get("related").is_none(), "{data}");
}
