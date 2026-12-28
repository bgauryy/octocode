//! Package trust signals against a recorded registry and a fake GitHub.
use super::*;
use crate::artifact::test_http::{RouteHttp, test_budget};
use crate::security_check::github_double::Double;
use crate::security_check::repository::{RepoFacts, RepoFailure};
use crate::security_check::{Net, RepositoryRead};
use octocode_contract_types::ErrorCode;
use octocode_providers::saved_answers::ReusedSince;
use octocode_test_support::json_fixture;

const DAY_MILLIS: i64 = 86_400_000;

fn contract() -> &'static SecurityContract {
    security_contract().expect("security block")
}

fn facts(stars: u64, days_since_push: u64) -> RepoFacts {
    let pushed = octocode_runtime_base::civil_date::unix_millis()
        - i64::try_from(days_since_push).expect("days") * DAY_MILLIS;
    RepoFacts {
        owner: "o".into(),
        name: "r".into(),
        stars: usize::try_from(stars).expect("stars"),
        pushed_at: Some(octocode_runtime_base::civil_date::iso8601_millis(pushed)),
        ..RepoFacts::default()
    }
}

fn registered(url: Option<&str>) -> Registered {
    Registered {
        repository: url.map(str::to_owned),
        ..Registered::default()
    }
}

async fn row(registered: Registered, github: Option<&dyn RepositoryRead>) -> Value {
    let http = RouteHttp::new();
    let budget = test_budget();
    let reused = ReusedSince::default();
    let net = Net {
        http: &http,
        budget: &budget,
        answers: None,
        reused: &reused,
        config: &crate::security_check::tests::default_config(),
        github,
        osv_api: octocode_runtime_base::execution::RuntimeLimits::DEFAULT.osv_api,
        deps_dev_api: octocode_runtime_base::execution::RuntimeLimits::DEFAULT.deps_dev_api,
        share: &crate::artifact::CallShare::new(),
    };
    let mut data = json_fixture(r#"{"sources": [{"source": "osv", "status": "found"}]}"#);
    let confirmed = crate::security_check::source::Confirmed {
        path: None,
        ecosystem: crate::artifact::query::artifact_type::osv_ecosystem(
            octocode_contract_types::ArtifactType::Npm,
        ),
        name: "lodash".into(),
        version: Some("4.17.20".into()),
        resume: None,
        release: None,
        import: None,
    };
    read(registered, &confirmed, &net).await.apply(&mut data);
    data
}

fn rules(data: &Value) -> Vec<&str> {
    data["cautions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|caution| caution["rule"].as_str())
        .collect()
}

#[tokio::test]
async fn stars_and_days_fire_one_past_the_contract_thresholds() {
    let policy = &contract().policy;
    let url = Some("https://github.com/o/r");
    let at = Double::repo(RepoRead::Found(facts(
        policy.low_traction_stars,
        policy.unmaintained_after_days,
    )));
    let data = row(registered(url), Some(&at)).await;
    assert!(rules(&data).is_empty(), "{data}");
    let low = Double::repo(RepoRead::Found(facts(
        policy.low_traction_stars - 1,
        policy.unmaintained_after_days,
    )));
    assert_eq!(
        rules(&row(registered(url), Some(&low)).await),
        ["lowTraction"]
    );
    let old = Double::repo(RepoRead::Found(facts(
        policy.low_traction_stars,
        policy.unmaintained_after_days + 1,
    )));
    assert_eq!(
        rules(&row(registered(url), Some(&old)).await),
        ["unmaintained"]
    );
}

#[tokio::test]
async fn a_found_repository_fills_the_block_policy_and_source() {
    // GitHub answers the advisory list too (none): it described the
    // repository and holds no advisory for the package, so the entry is
    // `noneKnown` (the description is the `repository` block).
    let github = Double::repo(RepoRead::Found(facts(5000, 1))).page(None, Vec::new(), None);
    let data = row(
        registered(Some("git+https://github.com/o/r.git")),
        Some(&github),
    )
    .await;
    assert_eq!(data["repository"]["stars"], 5000, "{data}");
    assert_eq!(data["repository"]["provenance"], "claimed");
    // The thresholds are stated once by the rules, never per row.
    assert!(data.get("policy").is_none(), "{data}");
    assert_eq!(data["sources"][1]["source"], "github");
    assert_eq!(data["sources"][1]["status"], "noneKnown");
    assert!(data.get("cautions").is_none(), "{data}");
}

#[tokio::test]
async fn registry_and_github_rules_fire_with_the_contract_levels() {
    let mut named = registered(Some("https://github.com/o/r"));
    named.deprecated = Some("use p2".into());
    named.yanked = true;
    let mut archived = facts(5000, 1);
    archived.archived = true;
    let github = Double::repo(RepoRead::Found(archived));
    let data = row(named.clone(), Some(&github)).await;
    assert_eq!(rules(&data), ["deprecated", "yanked", "archived"]);
    let missing = Double::repo(RepoRead::Missing);
    let data = row(named, Some(&missing)).await;
    assert!(rules(&data).contains(&"repositoryMissing"), "{data}");
    for caution in data["cautions"].as_array().expect("cautions") {
        let rule = contract()
            .rule(caution["rule"].as_str().expect("rule"))
            .expect("rule");
        let level = match rule.level {
            octocode_runtime_base::contracts::security::CautionLevel::Review => "review",
            octocode_runtime_base::contracts::security::CautionLevel::Note => "note",
        };
        assert_eq!(caution["level"], level, "{caution}");
    }
}

/// A registry's reason may or may not end its sentence: the caution ends once.
#[test]
fn a_yank_reason_ends_with_one_full_stop() {
    for (reason, why) in [
        (
            Some("Broken build."),
            "The registry yanked this version: Broken build.",
        ),
        (
            Some("Broken build"),
            "The registry yanked this version: Broken build.",
        ),
        (Some(" "), "The registry yanked this version."),
        (None, "The registry yanked this version."),
    ] {
        let found = registry_cautions(
            contract(),
            &Registered {
                yanked: true,
                yanked_reason: reason.map(str::to_owned),
                ..registered(Some("https://github.com/o/r"))
            },
        );
        assert_eq!(found[0]["why"], why, "{reason:?}");
    }
}

#[tokio::test]
async fn a_failed_trust_read_is_disclosed_and_keeps_the_osv_source() {
    let reason = "GitHub rate limit spent; resets at 2999-01-01T00:00:00Z.";
    let github = Double::repo(RepoRead::Failed(RepoFailure {
        code: ErrorCode::RateLimited,
        why: reason.into(),
    }));
    let data = row(registered(Some("https://github.com/o/r")), Some(&github)).await;
    assert_eq!(data["sources"][0]["source"], "osv");
    assert_eq!(data["sources"][1]["status"], "failed");
    // The entry says what was not read; the rate limit's own words are the
    // response's, said once ([`super::super::source::state_refusal`]).
    assert_eq!(data["sources"][1]["why"], "Repository not read.", "{data}");
    assert_eq!(data["sources"][1]["errorCode"], "rateLimited", "{data}");
    assert_eq!(data["notices"], json!([reason]), "{data}");
    assert!(
        !data["warnings"].to_string().contains("resets at"),
        "{data}"
    );
    assert_eq!(data["isPartial"], true, "{data}");
    assert!(data["partialReasons"].to_string().contains("sourceFailed"));
    assert!(
        data.get("repository").is_none() && data.get("policy").is_none(),
        "{data}"
    );
}

#[tokio::test]
async fn no_repository_is_a_note_and_a_foreign_host_is_not_covered() {
    let data = row(registered(None), None).await;
    assert_eq!(rules(&data), ["noSourceRepo"]);
    assert_eq!(data["cautions"][0]["level"], "note");
    assert_eq!(data["sources"].as_array().expect("sources").len(), 1);
    let data = row(registered(Some("https://gitlab.com/o/r")), None).await;
    assert_eq!(data["sources"][1]["status"], "notCovered", "{data}");
    assert!(data.get("cautions").is_none(), "{data}");
}

/// A review caution is named in the answer, so "none known to OSV" never stands
/// alone beside it; a note-level caution is not, and the raw text stays whole.
#[test]
fn the_answer_names_review_cautions_only() {
    let message = "use something else ".repeat(50);
    let trust = Trust {
        registered: Registered {
            deprecated: Some(message.clone()),
            ..registered(None)
        },
        repo: Repo::Unnamed,
        successor: None,
        advisories: None,
        first_page: true,
        scorecard: None,
    };
    let mut data = json_fixture(r#"{"answer": "x@1: none known to OSV."}"#);
    trust.apply(&mut data);
    let answer = data["answer"].as_str().expect("answer");
    assert!(answer.starts_with("x@1: none known to OSV."), "{answer}");
    assert!(answer.contains("deprecated"), "{answer}");
    assert!(!answer.contains("noSourceRepo"), "{answer}");
    assert!(
        data["cautions"][0]["why"]
            .as_str()
            .expect("why")
            .contains(message.trim()),
        "the registry text is kept whole"
    );
    let mut note_only = json_fixture(r#"{"answer": "x@1: none known to OSV."}"#);
    Trust {
        registered: registered(None),
        repo: Repo::Unnamed,
        successor: None,
        advisories: None,
        first_page: true,
        scorecard: None,
    }
    .apply(&mut note_only);
    assert_eq!(note_only["answer"], "x@1: none known to OSV.");
}

/// A registry's deprecation message is registry text: the output gate redacts a
/// secret in it as in any other leaf, and a long one reaches the row whole.
#[tokio::test]
async fn a_deprecation_message_is_redacted_by_the_gate_and_never_cut() {
    let secret = format!("ghp_{}", "a1B2c3D4e5".repeat(4));
    let (head, tail) = ("HEAD-OF-MESSAGE", "TAIL-OF-MESSAGE");
    let filler = "use the maintained fork instead. ".repeat(400);
    let message = format!("{head} {filler}token {secret} {filler}{tail}");
    let data = row(
        Registered {
            deprecated: Some(message.clone()),
            ..registered(Some("https://example.com/o/r"))
        },
        None,
    )
    .await;
    let shown = octocode_runtime_base::security::Sanitized::sealed(data);
    let why = shown["cautions"]
        .as_array()
        .expect("cautions")
        .iter()
        .find(|caution| caution["rule"] == "deprecated")
        .expect("a deprecated caution")["why"]
        .as_str()
        .expect("why")
        .to_owned();
    assert!(!why.contains(&secret), "{why}");
    assert!(why.contains("REDACTED"), "{why}");
    assert!(
        why.contains(head) && why.ends_with(tail),
        "cut: {}",
        why.len()
    );
    assert_eq!(
        why.matches(filler.as_str()).count(),
        2,
        "cut inside the text"
    );
}
