//! Many small sources judged together against a mocked provider (no billed
//! call): their units share the requests their text needs, each source is
//! answered from its own units, and the requests are billed once.
use super::super::TEXT;
use super::*;
use crate::clasify::Target;
use crate::clasify::units::tests::retry::Judging;
use crate::source_capture;
use serde_json::json;
use std::time::{Duration, Instant};
use wiremock::{Mock, MockServer, Request, ResponseTemplate, matchers::method};

/// The unit a question is about in a packed state (the target its label
/// names), else the state sent alone.
fn judged_text(state: &Value, question: &Value) -> String {
    let target = question["instructions"]["target"].as_str();
    if let Some(id) = target
        .and_then(|label| label.strip_prefix("`units."))
        .and_then(|rest| rest.split('`').next())
    {
        return state["units"][id][TEXT]
            .as_str()
            .unwrap_or_default()
            .to_owned();
    }
    state["content"][TEXT]
        .as_str()
        .or(state[TEXT].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// Yes (0.94) for a unit whose text holds `KEEP`, else no (0.03).
fn respond(request: &Request) -> ResponseTemplate {
    let body: Value = request.body_json().expect("request");
    let answers = body["questions"]
        .as_object()
        .expect("questions")
        .iter()
        .map(|(id, question)| {
            let noul = if judged_text(&body["state"], question).contains("KEEP") {
                0.94
            } else {
                0.03
            };
            (id.clone(), json!({"type":"noul","noul":noul}))
        })
        .collect::<serde_json::Map<_, _>>();
    ResponseTemplate::new(200).set_body_json(json!({
        "model":"jev-1.14.0","answers":answers,
        "usage":{"input_tokens":100,"output_tokens":1}
    }))
}

struct Mocked {
    executor: tokio::runtime::Runtime,
    server: MockServer,
    reader: Judging,
}

impl Mocked {
    fn start() -> Self {
        let executor = tokio::runtime::Runtime::new().expect("runtime");
        let server = executor.block_on(MockServer::start());
        executor.block_on(
            Mock::given(method("POST"))
                .respond_with(respond)
                .mount(&server),
        );
        let evaluator = Evaluator::new(
            Some(secrecy::SecretString::from(
                crate::judgment::test_identity::unique("packed"),
            )),
            server.uri(),
            crate::judgment::test_identity::unique("jev-packed"),
            octocode_providers::classification::provider(),
            Some(Duration::from_secs(20)),
            0,
            4,
        );
        let reader = Judging {
            evaluator,
            handle: executor.handle().clone(),
        };
        Self {
            executor,
            server,
            reader,
        }
    }

    fn sent(&self) -> usize {
        self.executor
            .block_on(self.server.received_requests())
            .expect("requests")
            .len()
    }
}

/// A row over `resources` with one predicate, as an `evaluate` row parses.
fn row(paths: &[String]) -> Row {
    let resources = paths
        .iter()
        .map(|path| {
            (
                path.clone(),
                json!({"tool": "localFetch", "query": {"path": path}}),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let query = json!({
        "operation": "evaluate",
        "resources": resources,
        "predicates": ["The code is marked to keep."],
        "view": "details"
    });
    crate::clasify::rows::parse_rows(std::slice::from_ref(&query), None)
        .pop()
        .expect("one row")
}

/// `count` small sources, as a caller's ranges of call sites are: a few
/// lines each; the sources numbered in `kept` say `KEEP`.
fn sources(count: usize, kept: &[usize]) -> Vec<(String, String)> {
    (0..count)
        .map(|index| {
            let marker = if kept.contains(&index) {
                "KEEP"
            } else {
                "drop"
            };
            (
                format!("src/caller{index}.rs"),
                format!(
                    "fn caller{index}() {{\n    let value = \"{marker}\";\n    run(value);\n}}\n"
                ),
            )
        })
        .collect()
}

fn scouted(mocked: &Mocked, row: &Row, path: &str, text: &str) -> Scouted {
    let source = json!({"tool": "localFetch", "query": {"path": path}});
    let state = json!({"source": {"path": path}, TEXT: text});
    super::super::scout(
        &Target::Source(source),
        &state,
        row,
        &mocked.reader.evaluator,
    )
    .expect("scouted")
}

fn captured(path: &str, text: &str) -> Box<Captured> {
    let lines = text.lines().count();
    Box::new(Captured {
        state: Value::Null,
        read: source_capture::read_lead(
            octocode_runtime_base::id::ToolId::LocalFetch,
            &json!({"path": path, "ranges": [{"startLine": 1, "endLine": lines}]}),
            Some(&"a1".repeat(32)),
        ),
        read_chars: text.chars().count(),
        read_pages: false,
        source: None,
        pin: None,
    })
}

/// Sources each far smaller than a request share requests: the plan of
/// many of them is what their units need packed, never one request per
/// source (measured: 37 small ranges planned 37 requests and were refused
/// under maxRequests 4).
#[test]
fn many_small_sources_plan_the_requests_their_units_need_packed() {
    let mocked = Mocked::start();
    let texts = sources(37, &[]);
    let paths: Vec<String> = texts.iter().map(|(path, _)| path.clone()).collect();
    let row = row(&paths);
    let scouted: Vec<Scouted> = texts
        .iter()
        .map(|(path, text)| scouted(&mocked, &row, path, text))
        .collect();
    let one = scouted[0].plan(&mocked.reader.evaluator, &row);
    assert_eq!(one.first, 1, "one small source is one request");
    let refs: Vec<&Scouted> = scouted.iter().collect();
    let packed = plan(&mocked.reader.evaluator, &row, &refs);
    let units: usize = scouted.iter().map(|source| source.units.len()).sum();
    let own = mocked.reader.evaluator.plan_units(&call(
        &row,
        row.context.as_deref(),
        &sent(&units_of(&refs)),
        None,
    ));
    assert_eq!(packed.units, scouted.len());
    assert_eq!(
        packed.first,
        u64::try_from(own.requests).unwrap(),
        "the packed units' own plan"
    );
    assert!(
        packed.first < u64::try_from(scouted.len()).unwrap(),
        "{} requests for {} sources of {units} units",
        packed.first,
        scouted.len()
    );
    assert_eq!(mocked.sent(), 0, "planning sends nothing");
}

fn units_of(sources: &[&Scouted]) -> Vec<Part> {
    units(sources.iter().copied())
}

/// Judged together, each source is answered from its own units only, the
/// requests sent are the plan's, and their usage is stated once.
#[test]
fn sources_judged_together_answer_each_source_and_bill_once() {
    let mocked = Mocked::start();
    let kept = [3, 11];
    let texts = sources(12, &kept);
    let paths: Vec<String> = texts.iter().map(|(path, _)| path.clone()).collect();
    let row = row(&paths);
    let scouted: Vec<Scouted> = texts
        .iter()
        .map(|(path, text)| scouted(&mocked, &row, path, text))
        .collect();
    let planned = plan(
        &mocked.reader.evaluator,
        &row,
        &scouted.iter().collect::<Vec<_>>(),
    );
    let context = ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(Instant::now() + Duration::from_secs(60)),
        response_window: None,
        github_credential: None,
    };
    let _enter = mocked.executor.handle().enter();
    let gate = mocked.reader.evaluator.gate();
    let price = reply::Price {
        planned: planned.first,
        ceiling: Some(planned.at_most),
        room: 0,
        tokens: Some(planned.tokens),
    };
    let outcomes = judge(
        &mocked.reader.evaluator,
        &Evaluations::default(),
        &row,
        scouted
            .into_iter()
            .zip(&texts)
            .map(|(scouted, (path, text))| (scouted, Some(captured(path, text))))
            .collect(),
        None,
        price,
        &mocked.reader,
        &context,
        &gate,
        true,
    );
    let sent = mocked.sent();
    assert_eq!(u64::try_from(sent).unwrap(), planned.first);
    assert!(
        sent < texts.len(),
        "{sent} requests for {} sources",
        texts.len()
    );
    assert_eq!(outcomes.len(), texts.len());
    let mut calls = 0;
    for (index, outcome) in outcomes.into_iter().enumerate() {
        let RowOutcome::Combined(combined) = outcome else {
            panic!("source {index} is answered");
        };
        let output = combined.finish();
        let noul = output["answers"]["p0"]["noul"]
            .as_f64()
            .or_else(|| {
                output["answers"].as_object().and_then(|answers| {
                    answers
                        .values()
                        .next()
                        .and_then(|answer| answer["noul"].as_f64())
                })
            })
            .unwrap_or_else(|| panic!("source {index}: {output:#}"));
        assert_eq!(
            noul >= crate::clasify::combined::YES,
            kept.contains(&index),
            "source {index}: {output:#}"
        );
        let used = output["usage"]["calls"].as_u64().unwrap_or(0);
        if index > 0 {
            assert_eq!(
                used, 0,
                "source {index} restates the shared requests: {output:#}"
            );
        }
        calls += used;
    }
    assert_eq!(calls, u64::try_from(sent).unwrap(), "billed once");
}
