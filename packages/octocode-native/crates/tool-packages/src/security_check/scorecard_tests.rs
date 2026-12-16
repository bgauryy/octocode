//! deps.dev's OpenSSF Scorecard on repository and package rows, against a
//! fake deps.dev at the HTTP boundary and a fake GitHub.
use super::*;
use crate::artifact::test_http::{RouteHttp, test_budget};
use crate::security_check::github_double::{Double, net};
use crate::security_check::osv_double::OsvPages;
use crate::security_check::repository::{RepoFailure, RepoRead, Visibility};
use octocode_contract_types::{SecurityCheckQuery, SecurityCheckView};
use octocode_providers::saved_answers::ReusedSince;
use octocode_runtime_base::execution::RuntimeLimits;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::test_support::assert_row_contract;

/// The path deps.dev answers `github.com/o/r` at.
const PROJECT: &str = "/v3/projects/github.com%2Fo%2Fr";

fn facts(visibility: Visibility) -> RepoFacts {
    RepoFacts {
        owner: "o".into(),
        name: "r".into(),
        stars: 5000,
        default_branch: "main".into(),
        pushed_at: Some("2999-01-01T00:00:00Z".into()),
        visibility,
        ..RepoFacts::default()
    }
}

/// Every score a check can have, each in turn: Scorecard's best, its worst,
/// inconclusive, and one between.
const SCORES: [i64; 4] = [MAX_SCORE, 0, -1, 7];

/// A deps.dev project answer whose Scorecard publishes every other check
/// Scorecard runs on GitHub, so the rest are left out.
fn published() -> Value {
    let checks = GITHUB_CHECKS
        .iter()
        .step_by(2)
        .zip(SCORES.iter().cycle())
        .map(|(name, score)| {
            json!({
                "name": name,
                "documentation": {"shortDescription": "s", "url": format!("https://docs.example/{name}")},
                "score": score,
                "reason": format!("reason of {name}"),
                "details": [],
            })
        })
        .collect::<Vec<_>>();
    json!({
        "projectKey": {"id": "github.com/o/r"},
        "starsCount": 5000,
        "scorecard": {
            "date": "2026-08-24T00:00:00Z",
            "repository": {"name": "github.com/O/R", "commit": "3fce3b5bb0236da2df6d99672afb8a719642eca7"},
            "scorecard": {"version": "v5.5.1", "commit": "d1fab88f54636ff366076edfc5c239f97b3c8e66"},
            "checks": checks,
            "overallScore": 4.7,
            "metadata": [],
        }
    })
}

/// The repository row of `o/r` as `view` states it, GitHub answering `read`.
async fn repository_row(http: &RouteHttp, read: RepoRead, view: SecurityCheckView) -> Value {
    let budget = test_budget();
    let reused = ReusedSince::default();
    let config = crate::security_check::tests::default_config();
    let github = Double::repo(read).page(None, Vec::new(), None);
    let data = crate::security_check::repository::run(
        ("o", "r"),
        None,
        view,
        &net(http, &budget, &reused, &config, &github),
    )
    .await
    .expect("repository row");
    assert_row_contract(ToolId::SecurityCheck, &data);
    data
}

fn deps_dev_entry(data: &Value) -> &Value {
    data["sources"]
        .as_array()
        .and_then(|sources| sources.iter().find(|entry| entry["source"] == SOURCE))
        .unwrap_or_else(|| panic!("a depsDev entry: {data}"))
}

/// The checks' names in order: a published list's `name`s, or a row's
/// `checks` keys (each check keyed by its name).
fn names(checks: &Value) -> Vec<&str> {
    match checks.as_object() {
        Some(keyed) => keyed.keys().map(String::as_str).collect(),
        None => checks
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|check| check["name"].as_str())
            .collect(),
    }
}

fn asked_deps_dev(http: &RouteHttp) -> usize {
    http.targets()
        .iter()
        .filter(|target| target.starts_with("/v3/projects/"))
        .count()
}

#[tokio::test]
async fn details_state_every_published_check_and_name_each_one_left_out() {
    let answer = published();
    let http = RouteHttp::new().json(PROJECT, answer.clone());
    let read = RepoRead::Found(facts(Visibility::Public));
    let data = repository_row(&http, read, SecurityCheckView::Details).await;
    let card = &data["scorecard"];
    let source = &answer["scorecard"];
    assert_eq!(card["score"], source["overallScore"], "{data}");
    let date = source["date"].as_str().expect("date");
    assert!(date.starts_with(card["scoredAt"].as_str().expect("a day")));
    assert_eq!(
        format!(
            "github.com/{}/{}",
            card["owner"].as_str().unwrap_or_default(),
            card["repo"].as_str().unwrap_or_default()
        ),
        source["repository"]["name"].as_str().unwrap_or_default()
    );
    assert_eq!(card["commitSha"], source["repository"]["commit"]);
    assert_eq!(card["version"], source["scorecard"]["version"]);
    // Every published check, in deps.dev's order, with its reason and documentation.
    assert_eq!(names(&card["checks"]), names(&source["checks"]));
    for given in source["checks"].as_array().expect("published") {
        let stated = &card["checks"][given["name"].as_str().expect("name")];
        assert_eq!(stated["score"], given["score"]);
        assert_eq!(stated["reason"], given["reason"]);
        assert_eq!(stated["docs"], given["documentation"]["url"]);
    }
    // Left out: exactly the checks Scorecard runs on GitHub that the result lacks.
    let published = names(&source["checks"]);
    let left_out = card["leftOut"]
        .as_array()
        .expect("leftOut")
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    assert!(!left_out.is_empty());
    for name in GITHUB_CHECKS {
        assert!(
            published.contains(&name) != left_out.contains(&name),
            "{name} is either published or left out: {data}"
        );
    }
    assert_eq!(deps_dev_entry(&data)["status"], "found");
    assert!(data.get("isPartial").is_none(), "{data}");
}

/// The summary names what failed: the score, its day and each check scoring
/// 0 to 9, by name and score. Reasons, the scan's commit and Scorecard
/// version, inconclusive checks and those left out are the details view's.
#[tokio::test]
async fn the_summary_names_each_failing_check_by_score_and_leaves_reasons_to_details() {
    let answer = published();
    let http = RouteHttp::new().json(PROJECT, answer.clone());
    let read = RepoRead::Found(facts(Visibility::Public));
    let data = repository_row(&http, read, SecurityCheckView::Summary).await;
    let card = &data["scorecard"];
    let failing = answer["scorecard"]["checks"]
        .as_array()
        .expect("published")
        .iter()
        .filter(|check| {
            check["score"]
                .as_i64()
                .is_some_and(|score| (0..MAX_SCORE).contains(&score))
        })
        .filter_map(|check| check["name"].as_str())
        .collect::<Vec<_>>();
    assert!(!failing.is_empty());
    assert_eq!(names(&card["checks"]), failing, "{data}");
    // Each failing check is its name and score alone.
    for (name, score) in card["checks"].as_object().expect("checks") {
        let given = answer["scorecard"]["checks"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|check| check["name"] == name.as_str())
            .unwrap_or_else(|| panic!("{name} published"));
        assert_eq!(score, &given["score"], "{data}");
    }
    for field in ["score", "scoredAt"] {
        assert!(card.get(field).is_some(), "{field}: {data}");
    }
    for field in [
        "owner",
        "repo",
        "commitSha",
        "version",
        "leftOut",
        "metadata",
    ] {
        assert!(card.get(field).is_none(), "{field}: {data}");
    }
}

#[tokio::test]
async fn a_scorecard_with_every_check_at_its_best_lists_none_in_the_summary() {
    let mut answer = published();
    for check in answer["scorecard"]["checks"]
        .as_array_mut()
        .expect("checks")
    {
        check["score"] = json!(MAX_SCORE);
    }
    let http = RouteHttp::new().json(PROJECT, answer);
    let read = RepoRead::Found(facts(Visibility::Public));
    let data = repository_row(&http, read, SecurityCheckView::Summary).await;
    assert!(data["scorecard"].get("checks").is_none(), "{data}");
    assert!(data["scorecard"]["score"].is_number(), "{data}");
}

#[tokio::test]
async fn a_project_deps_dev_lacks_or_holds_no_scorecard_for_is_unscored_never_clean() {
    let without = json!({"projectKey": {"id": "github.com/o/r"}, "starsCount": 5});
    for http in [
        RouteHttp::new().status(PROJECT, 404, json!("project not found")),
        RouteHttp::new().json(PROJECT, without),
    ] {
        for view in [SecurityCheckView::Details, SecurityCheckView::Summary] {
            let read = RepoRead::Found(facts(Visibility::Public));
            let data = repository_row(&http, read, view).await;
            assert!(data.get("scorecard").is_none(), "{data}");
            let entry = deps_dev_entry(&data);
            assert_eq!(entry["status"], "noneKnown", "{data}");
            let why = entry["why"].as_str().expect("why");
            assert!(why.contains("o/r") && why.contains("not clean"), "{why}");
            assert!(data.get("isPartial").is_none(), "{data}");
        }
    }
}

#[tokio::test]
async fn a_failed_deps_dev_read_leaves_the_row_partial_with_its_reason() {
    for http in [
        RouteHttp::new().status(PROJECT, 503, json!({"error": "unavailable"})),
        RouteHttp::new().status(PROJECT, 403, json!({"error": "denied"})),
        RouteHttp::new().fails(PROJECT, ErrorCode::Timeout),
        RouteHttp::new().bytes(PROJECT, "<html>"),
        // A Scorecard that names no scan: no commit, no day.
        RouteHttp::new().json(PROJECT, json!({"scorecard": {"overallScore": 3}})),
    ] {
        for view in [SecurityCheckView::Details, SecurityCheckView::Summary] {
            let read = RepoRead::Found(facts(Visibility::Public));
            let data = repository_row(&http, read, view).await;
            let entry = deps_dev_entry(&data);
            assert_eq!(entry["status"], "failed", "{data}");
            assert!(entry["errorCode"].is_string(), "{data}");
            assert!(
                entry["why"].as_str().is_some_and(|why| why.contains("o/r")),
                "{data}"
            );
            assert_eq!(data["isPartial"], true, "{data}");
            assert!(
                data["partialReasons"].to_string().contains("sourceFailed"),
                "{data}"
            );
            // A retry is offered exactly when the refusal may clear.
            let code: ErrorCode =
                serde_json::from_value(entry["errorCode"].clone()).expect("an error code");
            assert_eq!(
                data.get("retryable") == Some(&json!(true)),
                transient(code),
                "{data}"
            );
            assert!(data.get("scorecard").is_none(), "{data}");
            // GitHub's facts still stand.
            assert!(
                data["answer"]
                    .as_str()
                    .is_some_and(|answer| answer.contains("5000 stars")),
                "{data}"
            );
        }
    }
}

#[tokio::test]
async fn a_repository_not_known_to_be_public_is_never_named_to_deps_dev() {
    for visibility in [Visibility::NotPublic, Visibility::Unknown] {
        let http = RouteHttp::new().json(PROJECT, published());
        let read = RepoRead::Found(facts(visibility));
        let data = repository_row(&http, read, SecurityCheckView::Summary).await;
        assert_eq!(asked_deps_dev(&http), 0, "{:?}", http.targets());
        assert!(data.get("scorecard").is_none(), "{data}");
        let entry = deps_dev_entry(&data);
        assert_eq!(entry["status"], "notCovered", "{data}");
        assert!(data.get("isPartial").is_none(), "{data}");
    }
}

#[tokio::test]
async fn a_repository_github_did_not_describe_is_not_scored() {
    for read in [
        RepoRead::Missing,
        RepoRead::Failed(RepoFailure {
            code: ErrorCode::RateLimited,
            why: "quota".into(),
        }),
    ] {
        let http = RouteHttp::new().json(PROJECT, published());
        let data = repository_row(&http, read, SecurityCheckView::Details).await;
        assert_eq!(asked_deps_dev(&http), 0, "{:?}", http.targets());
        assert!(data.get("scorecard").is_none(), "{data}");
    }
}

#[tokio::test]
async fn deps_dev_is_asked_once_for_the_repository_github_names_url_encoded() {
    let http = RouteHttp::new().json("/v3/projects/github.com%2FNew-Owner%2Fr.js", published());
    let moved = RepoRead::Moved(RepoFacts {
        owner: "New-Owner".into(),
        name: "r.js".into(),
        ..facts(Visibility::Public)
    });
    let data = repository_row(&http, moved, SecurityCheckView::Details).await;
    assert_eq!(
        http.targets()
            .iter()
            .filter(|target| target.starts_with("/v3/projects/"))
            .collect::<Vec<_>>(),
        ["/v3/projects/github.com%2FNew-Owner%2Fr.js"],
    );
    assert!(http.seen().iter().all(|seen| !seen.authorized));
    assert_eq!(deps_dev_entry(&data)["status"], "found", "{data}");
}

/// The npm registry of `pkg`, whose 1.0.0 names `github.com/o/r`.
fn package_registry() -> RouteHttp {
    let manifest = json!({
        "name": "pkg",
        "version": "1.0.0",
        "repository": {"type": "git", "url": "git+https://github.com/o/r.git"},
    });
    RouteHttp::new()
        .json(
            "/pkg",
            json!({
                "name": "pkg",
                "dist-tags": {"latest": "1.0.0"},
                "versions": {"1.0.0": manifest.clone()},
            }),
        )
        .json("/pkg/1.0.0", manifest.clone())
        .json("/pkg/latest", manifest)
}

async fn package_row(http: &RouteHttp, github: &Double, view: SecurityCheckView) -> Value {
    let budget = test_budget();
    let reused = ReusedSince::default();
    let config = crate::security_check::tests::default_config();
    let data = crate::security_check::package::run(
        &crate::security_check::package::Package {
            view,
            ecosystem: crate::artifact::query::artifact_type::osv_ecosystem(
                octocode_contract_types::ArtifactType::Npm,
            ),
            release: None,
            name: "pkg",
            version: Some("1.0.0"),
            resume: None,
        },
        &net(http, &budget, &reused, &config, github),
    )
    .await
    .expect("package row");
    assert_row_contract(ToolId::SecurityCheck, &data);
    data
}

#[tokio::test]
async fn a_package_row_states_the_scorecard_of_its_public_source_repository() {
    let answer = published();
    for view in [SecurityCheckView::Details, SecurityCheckView::Summary] {
        let http = package_registry()
            .json(PROJECT, answer.clone())
            .osv_pages(vec![(200, json!({}))]);
        let github =
            Double::repo(RepoRead::Found(facts(Visibility::Public))).page(None, Vec::new(), None);
        let data = package_row(&http, &github, view).await;
        assert_eq!(asked_deps_dev(&http), 1, "{:?}", http.targets());
        assert_eq!(
            data["scorecard"]["score"], answer["scorecard"]["overallScore"],
            "{data}"
        );
        if view == SecurityCheckView::Summary {
            continue;
        }
        assert_eq!(
            data["scorecard"]["commitSha"], answer["scorecard"]["repository"]["commit"],
            "{data}"
        );
        assert_eq!(
            format!(
                "github.com/{}/{}",
                data["scorecard"]["owner"].as_str().unwrap_or_default(),
                data["scorecard"]["repo"].as_str().unwrap_or_default()
            ),
            answer["scorecard"]["repository"]["name"]
                .as_str()
                .unwrap_or_default(),
            "{data}"
        );
    }
}

#[tokio::test]
async fn a_package_whose_source_repository_is_not_public_names_it_to_no_one() {
    let http = package_registry()
        .json(PROJECT, published())
        .osv_pages(vec![(200, json!({}))]);
    let github =
        Double::repo(RepoRead::Found(facts(Visibility::NotPublic))).page(None, Vec::new(), None);
    let data = package_row(&http, &github, SecurityCheckView::Details).await;
    assert_eq!(asked_deps_dev(&http), 0, "{:?}", http.targets());
    assert_eq!(deps_dev_entry(&data)["status"], "notCovered", "{data}");
}

#[test]
fn the_preview_names_deps_dev_and_what_it_would_receive_on_condition() {
    let limits = RuntimeLimits::DEFAULT;
    let deps_dev_origin = url::Url::parse(limits.deps_dev_api)
        .expect("deps.dev base")
        .origin()
        .ascii_serialization();
    for (query, sends) in [
        (
            json!({"operation": "repository", "owner": "o", "repo": "r"}),
            "github.com/o/r",
        ),
        (
            json!({"operation": "url", "url": "https://github.com/o/r"}),
            "github.com/o/r",
        ),
        (
            json!({"operation": "package", "ecosystem": "npm", "packageName": "pkg"}),
            "source repository",
        ),
    ] {
        let query: SecurityCheckQuery = serde_json::from_value(query).expect("query");
        let plan = crate::security_check::preview(
            &query,
            "https://api.github.com",
            limits.osv_api,
            limits.deps_dev_api,
        )
        .expect("preview");
        let destination = plan["preview"]["destinations"]
            .as_array()
            .expect("destinations")
            .iter()
            .find(|destination| destination["provider"] == SOURCE)
            .unwrap_or_else(|| panic!("deps.dev named: {plan}"));
        assert_eq!(destination["origin"], deps_dev_origin, "{plan}");
        assert!(destination["when"].is_string(), "conditional: {plan}");
        assert!(destination["sends"].to_string().contains(sends), "{plan}");
    }
    for query in [
        json!({"operation": "commit", "ref": "a".repeat(40)}),
        json!({"operation": "advisory", "id": "GHSA-29mw-wpgm-hmr9"}),
    ] {
        let query: SecurityCheckQuery = serde_json::from_value(query).expect("query");
        let plan = crate::security_check::preview(
            &query,
            "https://api.github.com",
            limits.osv_api,
            limits.deps_dev_api,
        )
        .expect("preview");
        assert!(!plan.to_string().contains(SOURCE), "{plan}");
    }
}

/// Each check is keyed by its Scorecard name: the summary states a failing
/// check as `"name": score`, the details view every check as `"name":
/// {score, reason, docs}`. The scored commit is `commitSha`, as on every
/// tool, and the scored repository is stated only where it is not the
/// row's own `repository`.
#[tokio::test]
async fn checks_are_keyed_by_their_scorecard_name() {
    let mut answer = published();
    // deps.dev names the row's own repository: nothing to restate.
    answer["scorecard"]["repository"]["name"] = json!("github.com/o/r");
    let source = answer["scorecard"].clone();
    let http = RouteHttp::new().json(PROJECT, answer);
    let summary = repository_row(
        &http,
        RepoRead::Found(facts(Visibility::Public)),
        SecurityCheckView::Summary,
    )
    .await;
    let failing = source["checks"]
        .as_array()
        .expect("published")
        .iter()
        .filter(|check| {
            check["score"]
                .as_i64()
                .is_some_and(|score| (0..MAX_SCORE).contains(&score))
        })
        .map(|check| {
            (
                check["name"].as_str().unwrap_or_default(),
                check["score"].clone(),
            )
        })
        .collect::<Vec<_>>();
    let stated = summary["scorecard"]["checks"]
        .as_object()
        .unwrap_or_else(|| panic!("a map of checks: {summary}"))
        .iter()
        .map(|(name, score)| (name.as_str(), score.clone()))
        .collect::<Vec<_>>();
    assert_eq!(stated, failing, "{summary}");
    let details = repository_row(
        &http,
        RepoRead::Found(facts(Visibility::Public)),
        SecurityCheckView::Details,
    )
    .await;
    let card = &details["scorecard"];
    let checks = card["checks"]
        .as_object()
        .unwrap_or_else(|| panic!("a map of checks: {details}"));
    assert_eq!(
        checks.keys().map(String::as_str).collect::<Vec<_>>(),
        names(&source["checks"]),
        "{details}"
    );
    for given in source["checks"].as_array().expect("published") {
        let stated = &checks[given["name"].as_str().unwrap_or_default()];
        assert_eq!(stated["score"], given["score"], "{details}");
        assert_eq!(stated["reason"], given["reason"], "{details}");
        assert_eq!(stated["docs"], given["documentation"]["url"], "{details}");
    }
    assert_eq!(
        card["commitSha"], source["repository"]["commit"],
        "{details}"
    );
    assert!(card.get("commit").is_none(), "{details}");
    let served = octocode_runtime_base::test_support::staged_response(
        ToolId::SecurityCheck,
        vec![details.clone()],
    );
    let card = &served["results"][0]["data"]["scorecard"];
    for restated in ["owner", "repo"] {
        assert!(card.get(restated).is_none(), "{restated}: {served}");
    }
}

/// deps.dev states how long its answer stands (`max-age`), for a project it
/// holds and for one it lacks: a repeat within it is answered by the kept
/// answer, with nothing sent to deps.dev and nothing to disclose.
#[tokio::test]
async fn a_repeat_within_deps_devs_stated_lifetime_asks_deps_dev_nothing() {
    for (http, status) in [
        (RouteHttp::new().json(PROJECT, published()), "found"),
        (
            RouteHttp::new().status(PROJECT, 404, json!("project not found")),
            "noneKnown",
        ),
    ] {
        let http = http.header(PROJECT, "cache-control", "public, max-age=3600");
        let answers = octocode_providers::saved_answers::KeptAnswers::new(None);
        for _ in 0..2 {
            let budget = test_budget();
            let reused = ReusedSince::default();
            let config = crate::security_check::tests::default_config();
            let github = Double::repo(RepoRead::Found(facts(Visibility::Public))).page(
                None,
                Vec::new(),
                None,
            );
            let mut net = net(&http, &budget, &reused, &config, &github);
            net.answers = Some(&answers);
            let data = crate::security_check::repository::run(
                ("o", "r"),
                None,
                SecurityCheckView::Details,
                &net,
            )
            .await
            .expect("repository row");
            assert_eq!(deps_dev_entry(&data)["status"], status, "{data}");
            assert_eq!(reused.get(), None, "deps.dev vouched: nothing to disclose");
        }
        assert_eq!(asked_deps_dev(&http), 1, "{:?}", http.targets());
    }
}

/// Holds OSV's answer back for a bounded number of scheduler turns until
/// deps.dev was asked, and records, when OSV answers first, whether deps.dev
/// and GitHub's database had been asked by then.
struct BesideOsv<'a> {
    inner: RouteHttp,
    github: &'a Double,
    deps_dev_asked: std::sync::atomic::AtomicBool,
    /// At OSV's first answer: deps.dev asked, and GitHub database pages asked.
    at_osv: std::sync::Mutex<Option<(bool, usize)>>,
}

/// Scheduler turns OSV's answer waits for deps.dev: every branch of the row's
/// first reads takes a few, none waits on a clock.
const TURNS_BESIDE_OSV: usize = 64;

impl crate::artifact::ArtifactHttp for BesideOsv<'_> {
    fn get<'a>(
        &'a self,
        request: crate::artifact::ArtifactHttpRequest,
        budget: &'a octocode_io::budget::RequestBudget,
    ) -> crate::artifact::ArtifactHttpFuture<'a> {
        if request.url.path().starts_with("/v3/projects/") {
            self.deps_dev_asked
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.inner.get(request, budget)
    }

    fn post<'a>(
        &'a self,
        request: crate::artifact::ArtifactHttpRequest,
        body: Vec<u8>,
        budget: &'a octocode_io::budget::RequestBudget,
    ) -> crate::artifact::ArtifactHttpFuture<'a> {
        Box::pin(async move {
            for _ in 0..TURNS_BESIDE_OSV {
                if self
                    .deps_dev_asked
                    .load(std::sync::atomic::Ordering::SeqCst)
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
            self.at_osv.lock().expect("at osv").get_or_insert((
                self.deps_dev_asked
                    .load(std::sync::atomic::Ordering::SeqCst),
                self.github.global_asked().len(),
            ));
            self.inner.post(request, body, budget).await
        })
    }
}

/// Neither the source repository's Scorecard nor GitHub's database at the
/// confirmed version needs OSV's answer: both are asked while OSV is, not
/// after it, and the row states what each said.
#[tokio::test]
async fn a_package_rows_scorecard_and_githubs_database_are_read_beside_osv() {
    let github =
        Double::repo(RepoRead::Found(facts(Visibility::Public))).page(None, Vec::new(), None);
    let http = BesideOsv {
        inner: package_registry()
            .json(PROJECT, published())
            .osv_pages(vec![(200, json!({}))]),
        github: &github,
        deps_dev_asked: std::sync::atomic::AtomicBool::new(false),
        at_osv: std::sync::Mutex::new(None),
    };
    let budget = test_budget();
    let reused = ReusedSince::default();
    let config = crate::security_check::tests::default_config();
    let row = net(&http.inner, &budget, &reused, &config, &github);
    let net = crate::security_check::Net { http: &http, ..row };
    let data = crate::security_check::package::run(
        &crate::security_check::package::Package {
            view: SecurityCheckView::Details,
            ecosystem: crate::artifact::query::artifact_type::osv_ecosystem(
                octocode_contract_types::ArtifactType::Npm,
            ),
            release: None,
            name: "pkg",
            version: Some("1.0.0"),
            resume: None,
        },
        &net,
    )
    .await
    .expect("package row");
    assert_row_contract(ToolId::SecurityCheck, &data);
    assert_eq!(
        *http.at_osv.lock().expect("at osv"),
        Some((true, 1)),
        "deps.dev and GitHub's database asked by OSV's answer"
    );
    assert_eq!(asked_deps_dev(&http.inner), 1, "{:?}", http.inner.targets());
    assert_eq!(github.global_asked().len(), 1, "asked once");
    assert!(data["scorecard"]["score"].is_number(), "{data}");
}

/// Scorecard documents every check on one page, its `checks.md` at the
/// scoring version, each at `#<its name, lowercased>`: the block states that
/// page once and a check only a page of its own, so each check's
/// documentation reads back exactly. A check naming no page keeps the block
/// from naming one.
#[test]
fn the_checks_documentation_page_is_stated_once() {
    let page = "https://github.com/ossf/scorecard/blob/d1fab88f54636ff366076edfc5c239f97b3c8e66/docs/checks.md";
    let mut source = published()["scorecard"].clone();
    for check in source["checks"].as_array_mut().expect("checks") {
        let name = check["name"].as_str().expect("name").to_lowercase();
        check["documentation"]["url"] = json!(format!("{page}#{name}"));
    }
    // The first check is documented on a page of its own whose anchor is its
    // name: the page most checks share is still the one stated.
    let first = source["checks"][0]["name"]
        .as_str()
        .expect("name")
        .to_lowercase();
    source["checks"][0]["documentation"]["url"] =
        json!(format!("https://docs.example/own#{first}"));
    let card = block(&source);
    assert_eq!(card["docs"], json!(page), "{card}");
    let read_back = |card: &Value, name: &str| {
        card["checks"][name]["docs"].as_str().map_or_else(
            || {
                format!(
                    "{}#{}",
                    card["docs"].as_str().unwrap_or_default(),
                    name.to_lowercase()
                )
            },
            str::to_owned,
        )
    };
    let checks = source["checks"].as_array().expect("checks");
    for given in checks {
        let name = given["name"].as_str().expect("name");
        assert_eq!(
            read_back(&card, name),
            given["documentation"]["url"].as_str().expect("url")
        );
    }
    let stated = card["checks"]
        .as_object()
        .expect("checks")
        .values()
        .filter(|check| check.get("docs").is_some())
        .count();
    assert_eq!(
        stated, 1,
        "only the check documented elsewhere names a page: {card}"
    );
    let mut undocumented = source.clone();
    undocumented["checks"][1]["documentation"] = json!({"shortDescription": "s"});
    let card = block(&undocumented);
    assert!(card.get("docs").is_none(), "{card}");
    assert_eq!(
        read_back(&card, checks[2]["name"].as_str().expect("name")),
        checks[2]["documentation"]["url"].as_str().expect("url")
    );
}
