//! A sections row over a local file that spans several pages: its preview
//! states the price of what the live call sends first, and each live page
//! but the last says its `next` bills another.
use super::super::super::{RowOutcome, preview, rows::parse_rows};
use super::*;
use crate::clasify::units::tests::local::LocalText;
use crate::selection::transient_fake::Transient;

/// Enough lines that one request holds only part of the sections.
const LINES: usize = 6_000;

fn sections_row(max_requests: Option<u64>) -> Value {
    let mut row = json!({
        "operation": "sections",
        "resources": {"jobs": {"tool": "localFetch", "query": {"path": "jobs.txt"}}},
        "questions": {"copies": {"type": "noul", "instructions": "Names a copy."}}
    });
    if let Some(max) = max_requests {
        row["maxRequests"] = json!(max);
    }
    row
}

fn previewed(reader: &LocalText, mut query: Value) -> Value {
    query["preview"] = json!(true);
    let row = parse_rows(&[query], None).pop().expect("a row");
    let context = test_context(Duration::from_secs(60));
    match preview::row(reader.evaluator(), &row, reader, &context) {
        RowOutcome::Preview(out) => out,
        _ => panic!("a preview"),
    }
}

/// One call of the plan: `input` is the fresh row or an issued next.
fn page_of(reader: &LocalText, sessions: &Sessions, input: &Value) -> Value {
    let row = parse_rows(std::slice::from_ref(input), None)
        .pop()
        .expect("a row");
    let runtime = Runtime {
        sessions,
        access: [1; 32],
        can_resume: true,
    };
    let budget = Budget::new(reader.limits().selection);
    let gate = reader.evaluator().gate();
    let context = test_context(Duration::from_secs(60));
    let _enter = reader.handle().enter();
    match run(&row, input, reader, &context, runtime, &budget, &gate) {
        Ok(outcome) => outcome.output,
        Err(error) => panic!("a page: {error:?}"),
    }
}

fn warnings(output: &Value) -> Vec<&str> {
    output["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// The plan's sections, and how many are still to judge.
fn coverage(output: &Value) -> (u64, u64) {
    let coverage = &output["resources"]["jobs"]["coverage"];
    (
        coverage["totalSections"].as_u64().expect("sections"),
        coverage["remainingSections"].as_u64().unwrap_or(0),
    )
}

#[test]
fn a_preview_of_local_sections_prices_what_the_live_call_sends_first() {
    let provider = Transient::start();
    let reader = LocalText::new(&provider, LINES);
    // Without a cap the live call refuses the plan; with one it runs a page.
    for max in [None, Some(1)] {
        let shown = previewed(&reader, sections_row(max));
        assert!(provider.bodies().is_empty(), "a preview sends nothing");
        let sessions = Sessions::new(CacheConfig::derived(), None, "policy".into());
        let price = |output: &Value, field: &str| output[field].as_u64();
        let preview = &shown["preview"];
        assert!(price(preview, "inputTokensAtMost") > Some(0), "{shown:#}");
        let live = page_of(&reader, &sessions, &sections_row(max));
        for field in ["requestsPlanned", "requestsCeiling"] {
            assert!(price(preview, field).is_some(), "{field}: {shown:#}");
            assert_eq!(preview[field], live["usage"][field], "{field}: {live:#}");
        }
        if max.is_none() {
            assert_eq!(live["errorCode"], "classificationOverBudget", "{live:#}");
            continue;
        }
        // The price is one page's, and the preview says of how many sections.
        let (total, remaining) = coverage(&live);
        assert!(remaining > 0, "the plan spans pages: {live:#}");
        assert!(
            warnings(&shown)
                .iter()
                .any(|note| note.contains(&format!("{} of {total} sections", total - remaining))),
            "{shown:#}"
        );
    }
}

#[test]
fn a_preview_of_remote_sections_says_it_has_no_price() {
    let provider = Transient::start();
    let reader = LocalText::new(&provider, 1);
    let mut query = sections_row(Some(2));
    query["resources"]["remote"] = json!({"tool": "ghGetFileContent",
        "query": {"owner": "o", "repo": "r", "path": "a.md"}});
    let shown = previewed(&reader, query);
    assert!(
        shown["preview"].get("requestsPlanned").is_none(),
        "{shown:#}"
    );
    let notes = warnings(&shown);
    assert!(
        notes.len() == 1 && notes[0].contains("maxRequests") && notes[0].contains("page"),
        "{shown:#}"
    );
}

/// `maxRequests` holds each page of sections, not the walk, so every page
/// with a next says that it bills another and what is left; the last says
/// nothing.
#[test]
fn each_page_of_sections_but_the_last_says_its_next_bills() {
    let provider = Transient::start();
    let reader = LocalText::new(&provider, LINES);
    let sessions = Sessions::new(CacheConfig::derived(), None, "policy".into());
    let mut input = sections_row(Some(1));
    let mut pages = 0;
    loop {
        let sent = provider.bodies().len();
        let output = page_of(&reader, &sessions, &input);
        pages += 1;
        let calls = provider.bodies().len() - sent;
        assert_eq!(output["usage"]["calls"], calls, "{output:#}");
        let billed = warnings(&output)
            .into_iter()
            .filter(|note| note.contains("bills again"))
            .collect::<Vec<_>>();
        let next = &output["next"]["nextPage"]["input"]["queries"][0];
        if next.is_null() {
            assert!(billed.is_empty(), "{output:#}");
            break;
        }
        let (_, remaining) = coverage(&output);
        assert_eq!(billed.len(), 1, "{output:#}");
        for part in [
            format!("{calls} judge request"),
            format!("{remaining} sections remain"),
            "maxRequests (1)".to_owned(),
        ] {
            assert!(billed[0].contains(&part), "{part}: {}", billed[0]);
        }
        input = next.clone();
    }
    assert!(pages > 1, "the plan spans pages");
}
