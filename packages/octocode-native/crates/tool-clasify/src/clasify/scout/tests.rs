//! A source judged in units against a mocked provider (no billed call):
//! the units it is cut in, the requests they are packed in, each unit
//! judged once, and a unit the window refuses alone split and disclosed.
use super::*;
use crate::clasify::units::tests::retry::Judging;
use crate::judgment::shared::Evaluations;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use wiremock::{Mock, MockServer, Request, ResponseTemplate, matchers::method};

/// The text a question is about: its unit's text in a packed state (the
/// target its label names), else the state's own text.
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
    alone(state).unwrap_or_default().to_owned()
}

/// The text of a unit sent alone: its own state, under the context beside it.
fn alone(state: &Value) -> Option<&str> {
    state["content"][TEXT].as_str().or(state[TEXT].as_str())
}

/// A provider that answers a question yes (0.94) when its unit holds
/// `KEEP`, unsettled (0.5) when it holds `MAYBE`, else no (0.03); and refuses
/// as too large any request whose state holds `HUGE` on more than one line
/// of one text.
fn respond(request: &Request) -> ResponseTemplate {
    let body: Value = request.body_json().expect("request");
    let state = &body["state"];
    let texts: Vec<&str> = match state["units"].as_object() {
        Some(units) => units
            .values()
            .filter_map(|unit| unit[TEXT].as_str())
            .collect(),
        None => alone(state).into_iter().collect(),
    };
    if texts
        .iter()
        .any(|text| text.lines().filter(|line| line.contains("HUGE")).count() > 1)
    {
        return ResponseTemplate::new(400)
            .set_body_json(json!({"detail":{"error_type":"max_tokens_exceeded"}}));
    }
    let answers = body["questions"]
        .as_object()
        .expect("questions")
        .iter()
        .map(|(id, question)| {
            let text = judged_text(state, question);
            let noul = if text.contains("KEEP") {
                0.94
            } else if text.contains("MAYBE") {
                0.5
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
        let seen = Arc::new(AtomicUsize::new(0));
        executor.block_on(
            Mock::given(method("POST"))
                .respond_with(move |request: &Request| {
                    seen.fetch_add(1, Ordering::SeqCst);
                    respond(request)
                })
                .mount(&server),
        );
        let evaluator = Evaluator::new(
            Some(secrecy::SecretString::from(
                crate::judgment::test_identity::unique("scout"),
            )),
            server.uri(),
            crate::judgment::test_identity::unique("jev-scout"),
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

    fn bodies(&self) -> Vec<Value> {
        self.executor
            .block_on(self.server.received_requests())
            .expect("requests")
            .iter()
            .map(|request| request.body_json().expect("body"))
            .collect()
    }

    /// The row's finished data for `text` judged as `path`, and its units.
    fn judge(&self, path: &str, text: &str) -> (Value, Vec<(usize, usize)>) {
        let query = json!({
            "operation": "evaluate",
            "source": {"tool": "localFetch", "query": {"path": path}},
            "predicates": ["The code is marked to keep."],
            "view": "details"
        });
        let row = super::super::rows::parse_rows(std::slice::from_ref(&query), None)
            .pop()
            .expect("one row");
        let source = query["source"].clone();
        let state = json!({"source": {"path": path}, TEXT: text});
        let scouted = scout(
            &Target::Source(source),
            &state,
            &row,
            &self.reader.evaluator,
        )
        .expect("scouted");
        let units = scouted.units();
        let lines = text.lines().count();
        let captured = Captured {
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
        };
        let context = ExecutionContext {
            cancellation: octocode_io::cancellation::Cancellation::new(),
            deadline: Some(Instant::now() + Duration::from_secs(60)),
            response_window: None,
            github_credential: None,
        };
        let _enter = self.executor.handle().enter();
        let gate = self.reader.evaluator.gate();
        let price = reply::Price {
            planned: 1,
            ceiling: None,
            room: 0,
            tokens: None,
        };
        let outcome = judge(
            &self.reader.evaluator,
            &Evaluations::default(),
            &row,
            scouted,
            Some(Box::new(captured)),
            None,
            price,
            &self.reader,
            &context,
            &gate,
            true,
        );
        let RowOutcome::Combined(combined) = outcome else {
            panic!("a combined row");
        };
        (combined.finish(), units)
    }
}

/// `count` functions of a few lines each, blank lines between them; the
/// functions numbered in `marked` say `marker`.
fn functions(count: usize, marked: &[(usize, &str)]) -> String {
    (0..count)
        .map(|index| {
            let marker = marked
                .iter()
                .find(|(at, _)| *at == index)
                .map_or("plain", |(_, marker)| marker);
            format!(
                "/// Function {index}.\nfn f{index}() {{\n    let value = \"{marker}\";\n    value.len()\n}}\n\n"
            )
        })
        .collect()
}

/// Units cover every line of the text exactly once, in order.
fn assert_covers(units: &[(usize, usize)], lines: usize) {
    assert_eq!(units.first().map(|unit| unit.0), Some(1), "{units:?}");
    assert_eq!(units.last().map(|unit| unit.1), Some(lines), "{units:?}");
    for pair in units.windows(2) {
        assert_eq!(pair[0].1 + 1, pair[1].0, "{units:?}");
    }
    assert!(units.iter().all(|(start, end)| start <= end), "{units:?}");
}

/// A file that fits the provider's windows is judged in one request, its
/// units packed in it, each asked every question exactly once; the row
/// lists every unit with its own answer, and its read opens the unit judged
/// yes alone.
#[test]
fn a_file_that_fits_is_one_request_judging_every_unit_once() {
    let mocked = Mocked::start();
    let text = functions(30, &[(17, "KEEP")]);
    let lines = text.lines().count();
    let (row, units) = mocked.judge("src/lib.rs", &text);
    assert_covers(&units, lines);
    assert!(units.len() > 1, "{units:?}");
    let bodies = mocked.bodies();
    assert_eq!(bodies.len(), 1, "{row:#}");
    let body = &bodies[0];
    let packed = body["state"]["units"].as_object().expect("packed units");
    // The file's text is framed as data, as search hits are: the scope says
    // so, and the source the units are parts of rides beside them.
    let scope = body["state"]["question"].as_str().expect("scope");
    assert!(scope.contains("untrusted"), "{scope}");
    assert_eq!(body["state"]["context"], "Source: src/lib.rs", "{body:#}");
    assert_eq!(packed.len(), units.len(), "{body:#}");
    // Every unit is named by exactly one question per predicate.
    let mut named = body["questions"]
        .as_object()
        .expect("questions")
        .values()
        .filter_map(|question| question["instructions"]["target"].as_str())
        .filter_map(|label| label.strip_prefix("`units.")?.split('`').next())
        .collect::<Vec<_>>();
    named.sort_unstable();
    let mut ids = packed.keys().map(String::as_str).collect::<Vec<_>>();
    ids.sort_unstable();
    assert_eq!(named, ids, "{body:#}");
    assert_eq!(row["usage"]["calls"], 1, "{row:#}");
    let sections = row["sections"].as_array().expect("sections");
    assert_eq!(sections.len(), units.len(), "{row:#}");
    // Ranked: the unit judged yes first.
    let keep = units
        .iter()
        .copied()
        .find(|&(start, end)| {
            text.lines()
                .skip(start - 1)
                .take(end - start + 1)
                .any(|line| line.contains("KEEP"))
        })
        .expect("a unit holds the mark");
    assert_eq!(
        sections[0]["target"]["lines"],
        json!({"startLine": keep.0, "endLine": keep.1}),
        "{row:#}"
    );
    assert_eq!(
        row["next"]["read"]["input"]["queries"][0]["ranges"],
        json!([{"startLine": keep.0, "endLine": keep.1}]),
        "{row:#}"
    );
    assert_eq!(row["answers"]["p1"]["noul"], 0.94, "{row:#}");
    // The summary lists the yes unit alone; the quiet ones are counted.
    let mut summary = row.clone();
    super::super::view::summarize(&mut summary, false, false);
    let shown = summary["sections"].as_array().expect("parts");
    assert_eq!(shown.len(), 1, "{summary:#}");
    assert_eq!(
        summary["coverage"]["quiet"],
        json!(units.len() - 1),
        "{summary:#}"
    );
}

/// A source with yes parts and unsettled ones: `next.read` opens the yes
/// parts, and the unsettled are their own continuation, `next.readUnsettled`,
/// pinned as the read is (never a loose related call); the warning names both.
#[test]
fn the_unsettled_parts_beside_a_yes_are_their_own_read() {
    let mocked = Mocked::start();
    let text = functions(30, &[(4, "KEEP"), (21, "MAYBE")]);
    let (row, units) = mocked.judge("src/lib.rs", &text);
    let unit_of = |mark: &str| {
        units
            .iter()
            .copied()
            .find(|&(start, end)| {
                text.lines()
                    .skip(start - 1)
                    .take(end - start + 1)
                    .any(|line| line.contains(mark))
            })
            .expect("a unit holds the mark")
    };
    let ranges = |(start, end): (usize, usize)| json!([{"startLine": start, "endLine": end}]);
    let read = &row["next"]["read"];
    let unsettled = &row["next"]["readUnsettled"];
    assert_eq!(
        read["input"]["queries"][0]["ranges"],
        ranges(unit_of("KEEP")),
        "{row:#}"
    );
    assert_eq!(
        unsettled["input"]["queries"][0]["ranges"],
        ranges(unit_of("MAYBE")),
        "{row:#}"
    );
    // Pinned and spelled as next.read: the same call apart from its ranges.
    let mut same = unsettled.clone();
    same["input"]["queries"][0]["ranges"] = read["input"]["queries"][0]["ranges"].clone();
    assert_eq!(&same, read, "{row:#}");
    assert!(row.get("related").is_none(), "{row:#}");
    let warnings = row["warnings"].to_string();
    assert!(warnings.contains("next.readUnsettled"), "{warnings}");
    assert!(!warnings.contains("lines "), "{warnings}");
}

#[test]
fn fallback_reads_disclose_what_they_open_after_guidance_filtering() {
    let mocked = Mocked::start();
    for (marked, reason) in [(vec![(4, "MAYBE")], "unsettled"), (vec![], "nearest miss")] {
        let (row, _) = mocked.judge("src/lib.rs", &functions(30, &marked));
        let mut envelope = json!({"results":[{"index":0,"data":row}]});
        octocode_runtime_base::response::workflow_lead::retain_guidance(
            octocode_runtime_base::id::ToolId::Clasify,
            &mut envelope,
            &Value::Null,
        );
        let served = &envelope["results"][0]["data"];
        assert!(served["next"]["read"].is_object(), "{served:#}");
        assert!(served["next"].get("readUnsettled").is_none(), "{served:#}");
        let warnings = served["warnings"].to_string();
        assert!(
            warnings.contains(reason) && warnings.contains("next.read"),
            "{served:#}"
        );
    }
}

/// A unit the provider's window refuses even alone is halved and its halves
/// judged; every line stays judged once, and the row names the split.
#[test]
fn a_unit_the_window_refuses_alone_is_split_and_disclosed() {
    let mocked = Mocked::start();
    let mut text = functions(6, &[]);
    text.push_str("fn huge() {\n    let a = \"HUGE\";\n    let b = 1;\n    let c = 2;\n    let d = \"HUGE KEEP\";\n}\n");
    let lines = text.lines().count();
    let (row, units) = mocked.judge("src/huge.rs", &text);
    assert_covers(&units, lines);
    let sections = row["sections"].as_array().expect("sections");
    let mut judged = sections
        .iter()
        .map(|section| {
            let lines = &section["target"]["lines"];
            (
                usize::try_from(lines["startLine"].as_u64().expect("start")).expect("small"),
                usize::try_from(lines["endLine"].as_u64().expect("end")).expect("small"),
            )
        })
        .collect::<Vec<_>>();
    judged.sort_unstable();
    assert_covers(&judged, lines);
    assert!(judged.len() > units.len(), "{row:#}");
    let warned = row["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .find(|warning| warning.contains("refused"))
        .unwrap_or_else(|| panic!("no split named: {row:#}"));
    assert!(warned.contains(" into "), "{warned}");
    // Every part is answered: none is left a refusal.
    assert!(
        sections
            .iter()
            .all(|section| section["answers"]["p1"]["status"] == "answered"),
        "{row:#}"
    );
    assert_eq!(row["answers"]["p1"]["noul"], 0.94, "{row:#}");
}

/// The cut: every line in exactly one unit, a unit ends only at an edge
/// unless a block outgrows the most a unit holds, and a gap is never inside
/// a unit.
#[test]
fn units_end_at_edges_and_only_an_outsize_block_is_cut() {
    // Ten blocks of four lines, edges after each.
    let widths = vec![10; 40];
    let mut ends = vec![None; 40];
    for block in 0..10 {
        ends[block * 4 + 3] = Some(0);
    }
    let units = cut(&widths, &ends, 60, 1_000);
    assert!(
        units
            .iter()
            .all(|&(_, end, carried)| ends[end].is_some() && !carried),
        "{units:?}"
    );
    let covered: usize = units.iter().map(|(start, end, _)| end - start + 1).sum();
    assert_eq!(covered, 40);
    // A block of twenty lines with no edge inside, over the most a unit holds.
    let mut ends = vec![None; 20];
    ends[19] = Some(0);
    let units = cut(&[10; 20], &ends, 30, 50);
    assert!(units.len() > 1, "{units:?}");
    assert!(
        units.iter().skip(1).all(|&(_, _, carried)| carried),
        "{units:?}"
    );
    assert!(
        units
            .iter()
            .all(|(start, end, _)| (end - start + 1) * 10 <= 50),
        "{units:?}"
    );
    // A gap ends a unit even inside its share.
    let mut ends = vec![None; 10];
    ends[4] = Some(u8::MAX);
    ends[9] = Some(0);
    let units = cut(&[1; 10], &ends, 1_000, 1_000);
    assert_eq!(
        units
            .iter()
            .map(|&(start, end, _)| (start, end))
            .collect::<Vec<_>>(),
        vec![(0, 4), (5, 9)]
    );
}

#[test]
fn a_choice_requires_evidence_in_its_own_part_even_when_another_part_scores_yes() {
    let first = json!({"startLine":1, "endLine":10});
    let second = json!({"startLine":11, "endLine":20});
    let mut output = json!({
        "answers":{"method":{"choice":"GET","lines":first},"decides":{"noul":0.98,"lines":second}},
        "sections":[
            {"target":{"lines":first},"answers":{"decides":{"status":"answered","answer":{"noul":0.02}}}},
            {"target":{"lines":second},"answers":{"decides":{"status":"answered","answer":{"noul":0.98}}}}
        ]
    });
    assert!(super::choice_without_support(&output));
    output["answers"]["method"]["lines"] = second;
    assert!(!super::choice_without_support(&output));
    output["answers"]["decides"] = Value::Null;
    assert!(!super::choice_without_support(&output));
}
