//! A units row held to its ceiling whose shared transient retries run out:
//! the units left unanswered are transient error cells, never dropped or
//! guessed, and `next.retry` asks only them again, priced; run, it judges
//! only them.
use super::*;
use crate::judgment::Evaluator;
use crate::selection::transient_fake::Transient;
use octocode_runtime_base::config::ConfigOutput;
use octocode_runtime_base::execution::availability::ToolAvailability;
use octocode_runtime_base::execution::{ExecutionError, RuntimeLimits};
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::security::Sanitized;
use octocode_runtime_base::security::{CheckedQuery, ContentSecurity};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

static SECURITY: std::sync::LazyLock<ContentSecurity> =
    std::sync::LazyLock::new(ContentSecurity::new);

static LIMITS: RuntimeLimits = RuntimeLimits::DEFAULT;

static CONFIG: std::sync::LazyLock<ConfigOutput> = std::sync::LazyLock::new(|| {
    use octocode_runtime_base::config::{ConfigInput, FileInput, RuntimeSurface, resolve_config};
    let missing = |path: &str| FileInput::Missing { path: path.into() };
    resolve_config(&ConfigInput {
        env: Default::default(),
        cwd: "/synthetic/cwd".into(),
        os_home: "/synthetic".into(),
        global_env: missing("/synthetic/.octocode/.env"),
        project_env: missing("/synthetic/cwd/.octocode/.env"),
        config_file: missing("/synthetic/.octocode/.octocoderc"),
        project_config_file: missing("/synthetic/cwd/.octocode/.octocoderc"),
        runtime_surface: RuntimeSurface::Cli,
    })
});

/// A reader that only judges: a `content` row reads no source.
pub(in crate::clasify) struct Judging {
    pub(in crate::clasify) evaluator: Evaluator,
    pub(in crate::clasify) handle: tokio::runtime::Handle,
}

impl SourceReader for Judging {
    fn paths(&self) -> &PathPolicy {
        panic!("a content row reads no path")
    }
    fn read_paths(&self) -> &PathPolicy {
        panic!("a content row reads no path")
    }
    fn security(&self) -> &ContentSecurity {
        &SECURITY
    }
    fn config(&self) -> &ConfigOutput {
        &CONFIG
    }
    fn limits(&self) -> &RuntimeLimits {
        &LIMITS
    }
    fn home(&self) -> &Path {
        panic!("a content row reads no home")
    }
    fn handle(&self) -> &tokio::runtime::Handle {
        &self.handle
    }
    fn availability(&self) -> &ToolAvailability {
        panic!("a content row checks no availability")
    }
    fn evaluator(&self) -> &Evaluator {
        &self.evaluator
    }
    fn output(
        &self,
        _tool: ToolId,
    ) -> &'static dyn octocode_runtime_base::response::output::ToolOutput {
        panic!("a content row finishes no tool output")
    }
    fn execute(
        &self,
        _: ToolId,
        _: &CheckedQuery,
        _: &ExecutionContext,
    ) -> Result<(Sanitized, Option<String>), ExecutionError> {
        panic!("a content row runs no tool")
    }
    fn artifact_preview_destinations(
        &self,
        _: &octocode_contract_types::ArtifactSearchQuery,
    ) -> Result<Vec<Value>, ClassificationError> {
        panic!("a content row previews no source")
    }
    fn retained_github_identity(
        &self,
        _: &ExecutionContext,
    ) -> Result<Option<String>, ClassificationError> {
        Ok(None)
    }
    fn validate_retained_github_identity(
        &self,
        _: Option<&str>,
        _: &ExecutionContext,
    ) -> Result<(), ClassificationError> {
        Ok(())
    }
    fn text_capture_limit(&self) -> usize {
        panic!("a content row captures nothing")
    }
    fn capture_local_text(
        &self,
        _: &Value,
        _: &ExecutionContext,
    ) -> Result<(String, PathBuf, String), ClassificationError> {
        panic!("a content row captures nothing")
    }
    fn capture_github_content(
        &self,
        _: &Value,
        _: &ExecutionContext,
        _: usize,
    ) -> Result<octocode_github::ContentResponse, ClassificationError> {
        panic!("a content row captures nothing")
    }
}

/// The row's data, as the call states it.
fn judged(reader: &Judging, query: &Value, can_resume: bool) -> Value {
    let row = super::super::super::rows::parse_rows(std::slice::from_ref(query), None)
        .pop()
        .expect("one row");
    let super::super::super::Input::Judge(super::super::super::Target::Content(content)) =
        &row.input
    else {
        panic!("a content row");
    };
    let context = ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(Instant::now() + Duration::from_secs(60)),
        response_window: None,
        github_credential: None,
    };
    let gate = reader.evaluator.gate();
    match judge_items(
        &reader.evaluator,
        &Evaluations::default(),
        &row,
        content,
        reader,
        &context,
        &gate,
        can_resume,
    ) {
        RowOutcome::Units(Ok(units)) => units.finish(),
        _ => panic!("a units row"),
    }
}

#[test]
fn spent_shared_retries_leave_transient_units_that_next_retry_asks_again_alone() {
    let provider = Transient::start();
    let reader = Judging {
        // One transient retry, shared by the row.
        evaluator: provider.evaluator(1),
        handle: provider.executor.handle().clone(),
    };
    let query = json!({
        "operation": "evaluate",
        "each": true,
        "content": ["a fine entry", "b FAIL entry", "c FAIL entry"],
        "questions": {"keep": {"type": "noul", "instructions": "Is the entry fine?"}}
    });
    let first = judged(&reader, &query, true);
    // The items share one request, which fails and takes the one shared
    // retry: the ceiling, all sent, and every send counted.
    let sent = provider.bodies().len();
    assert_eq!(first["usage"]["calls"], json!(sent), "{first:#}");
    assert!(
        first["usage"]["calls"].as_u64() <= first["usage"]["requestsCeiling"].as_u64(),
        "{first:#}"
    );
    assert!(
        first["usage"]["requestsPlanned"].as_u64() < first["usage"]["calls"].as_u64(),
        "the retry is past the plan: {first:#}"
    );
    // Every unit of the failed request is unanswered for a transient reason.
    let failed = ["0", "1", "2"];
    for key in failed {
        let cell = &first["units"][key]["keep"];
        assert_eq!(cell["status"], "error", "{first:#}");
        let code = cell["error"]["errorCode"].as_str().expect("code");
        assert_eq!(
            octocode_runtime_base::id::error_class(code),
            octocode_runtime_base::id::error_codes::ErrorClass::Transient,
            "{first:#}"
        );
    }
    assert_eq!(first["coverage"]["error"], json!(failed.len()), "{first:#}");
    // The retry asks only the unanswered units, at their own ceiling.
    let retry = &first["next"]["retry"];
    assert_eq!(retry["tool"], "clasify", "{first:#}");
    let again = &retry["input"]["queries"][0];
    assert_eq!(again["retryUnits"], json!(failed), "{first:#}");
    assert!(again["maxRequests"].as_u64() >= Some(1), "{first:#}");
    assert_eq!(again["content"], query["content"]);
    let mut envelope = json!({"results":[{"index":0,"data":first}]});
    octocode_runtime_base::response::workflow_lead::retain_guidance(
        ToolId::Clasify,
        &mut envelope,
        &Value::Null,
    );
    let served = &envelope["results"][0]["data"];
    assert_eq!(&served["next"]["retry"], retry);
    assert!(
        served["warnings"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|hint| hint.as_str().is_some_and(|hint| hint
                .contains("next.retry asks only them")
                && hint.contains("billed"))),
        "{first:#}"
    );

    // Run, once the provider answers, it judges them within that ceiling.
    provider.heal();
    let second = judged(&reader, again, true);
    let more = (provider.bodies().len() - sent) as u64;
    assert!(
        more >= 1 && Some(more) <= again["maxRequests"].as_u64(),
        "{second:#}"
    );
    assert_eq!(
        second["coverage"]["totalUnits"],
        json!(failed.len()),
        "{second:#}"
    );
    assert_eq!(
        second["coverage"]["answered"],
        json!(failed.len()),
        "{second:#}"
    );
    for key in failed {
        assert_eq!(
            second["units"][key]["keep"],
            json!({"noul": 0.9}),
            "{second:#}"
        );
    }
    assert!(second["next"].get("retry").is_none(), "{second:#}");
}

/// A cap that holds every planned request but not the shared retries
/// admits the row with the retries it leaves room for: one item under
/// `maxRequests: 1` is judged, its stated ceiling the cap, never refused
/// for retries it may not need.
#[test]
fn a_cap_that_holds_the_planned_requests_admits_the_row_with_fewer_retries() {
    let provider = Transient::start();
    let reader = Judging {
        evaluator: provider.evaluator(3),
        handle: provider.executor.handle().clone(),
    };
    let query = json!({
        "operation": "evaluate",
        "each": true,
        "content": ["a fine entry"],
        "questions": {"keep": {"type": "noul", "instructions": "Is the entry fine?"}},
        "maxRequests": 1
    });
    let row = judged(&reader, &query, true);
    assert!(row.get("errorCode").is_none(), "{row:#}");
    assert_eq!(provider.bodies().len(), 1, "{row:#}");
    assert_eq!(row["usage"]["calls"], 1, "{row:#}");
    assert_eq!(row["usage"]["requestsCeiling"], 1, "{row:#}");
    assert_eq!(row["units"]["0"]["keep"], json!({"noul": 0.9}), "{row:#}");
}

/// A runtime that keeps nothing cannot carry `retryUnits`: its related
/// retry is the whole row at the row's ceiling, and its warning says so.
#[test]
fn without_saved_work_the_retry_is_the_whole_row_at_its_ceiling() {
    let provider = Transient::start();
    let reader = Judging {
        evaluator: provider.evaluator(1),
        handle: provider.executor.handle().clone(),
    };
    let query = json!({
        "operation": "evaluate",
        "each": true,
        "content": ["a fine entry", "b FAIL entry"],
        "questions": {"keep": {"type": "noul", "instructions": "Is the entry fine?"}}
    });
    let first = judged(&reader, &query, false);
    assert!(first["next"].get("retry").is_none(), "{first:#}");
    let related = first["related"]
        .as_array()
        .and_then(|calls| calls.iter().find(|call| call["tool"] == "clasify"))
        .expect("a related retry");
    let again = &related["input"]["queries"][0];
    assert!(again.get("retryUnits").is_none(), "{first:#}");
    assert_eq!(
        again["maxRequests"], first["usage"]["requestsCeiling"],
        "{first:#}"
    );
    assert!(
        first["warnings"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|hint| hint
                .as_str()
                .is_some_and(|hint| hint.contains("asks every unit"))),
        "{first:#}"
    );
}

/// A retry names at most the input gate's array bound of unit keys, so its
/// own cursor is admitted: more unanswered units take more retries
/// (`next.retry`, `next.retry2`, …), each priced alone.
#[test]
fn unanswered_units_past_the_array_bound_take_more_retries() {
    let query = json!({
        "operation": "evaluate",
        "each": true,
        "content": ["a", "b", "c"],
        "questions": {"keep": {"type": "noul", "instructions": "Is the entry fine?"}}
    });
    let row = super::super::super::rows::parse_rows(std::slice::from_ref(&query), None)
        .pop()
        .expect("one row");
    let mut outcome = UnitsOutcome {
        output: json!({"units": {}}),
        spends: Vec::new(),
        refused: 0,
        reads: reads::HitReads::default(),
        walk_spend: None,
        price: reply::Price {
            planned: 3,
            ceiling: Some(6),
            room: 3,
            tokens: Some(0),
        },
        retries: vec![
            Retry {
                keys: vec!["0".into()],
                ceiling: 4,
            },
            Retry {
                keys: vec!["1".into(), "2".into()],
                ceiling: 5,
            },
        ],
    };
    outcome.offer_retry(&row, true);
    let next = &outcome.output["next"];
    let part = |name: &str| next[name]["input"]["queries"][0].clone();
    assert_eq!(part("retry")["retryUnits"], json!(["0"]), "{next:#}");
    assert_eq!(part("retry")["maxRequests"], 4, "{next:#}");
    assert_eq!(part("retry2")["retryUnits"], json!(["1", "2"]), "{next:#}");
    assert_eq!(part("retry2")["maxRequests"], 5, "{next:#}");
    let hint = outcome.output["warnings"][0].as_str().expect("warning");
    assert!(
        hint.contains("next.retry through next.retry2")
            && hint.contains(&format!("{RETRY_KEYS} units each"))
            && hint.contains("at most 9 requests"),
        "{hint}"
    );
    assert_eq!(RETRY_KEYS, octocode_runtime_base::id::MAX_INPUT_ARRAY_ITEMS);
}

#[test]
fn collapsed_kinds_offer_the_failed_line_and_can_replay_it() {
    let provider = Transient::start();
    let reader = Judging {
        evaluator: provider.evaluator(0),
        handle: provider.executor.handle().clone(),
    };
    let query = json!({
        "operation":"evaluate","collapse":true,
        "source":{"tool":"localFetch","query":{"path":"run.log"}},
        "questions":{"keep":{"type":"noul","instructions":"Was the job successful?"}}
    });
    let run = |query: &Value, saved| {
        let row = super::super::super::rows::parse_rows(std::slice::from_ref(query), None)
            .pop()
            .expect("one row");
        let context = ExecutionContext {
            cancellation: octocode_io::cancellation::Cancellation::new(),
            deadline: Some(Instant::now() + Duration::from_secs(60)),
            response_window: None,
            github_credential: None,
        };
        let gate = reader.evaluator.gate();
        match judge_kinds(
            &reader.evaluator,
            &Evaluations::default(),
            &row,
            "FAIL\nFAIL",
            &reader,
            &context,
            &gate,
            saved,
        ) {
            RowOutcome::Units(Ok(units)) => units.finish(),
            _ => panic!("a collapsed source"),
        }
    };
    let first = run(&query, true);
    let retry = &first["next"]["retry"]["input"]["queries"][0];
    assert_eq!(retry["retryUnits"], json!(["1"]), "{first:#}");
    assert_eq!(retry["collapse"], true);
    assert_eq!(first["coverage"]["error"], 1);
    let fresh = run(&query, false);
    assert!(fresh["next"].get("retry").is_none());
    assert_eq!(
        fresh["related"][0]["input"]["queries"][0]["collapse"], true,
        "{fresh:#}"
    );
    provider.heal();
    let answered = run(retry, true);
    assert_eq!(answered["coverage"]["answered"], 1, "{answered:#}");
    assert_eq!(answered["units"]["1"]["keep"]["noul"], 0.9);
    assert!(answered["next"].get("retry").is_none());
}
