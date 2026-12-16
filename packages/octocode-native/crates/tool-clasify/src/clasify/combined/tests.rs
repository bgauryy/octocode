//! The combination rules of a sectioned source, one per question type.
use super::*;
use octocode_test_support::json_fixture;

fn section(start: u64, end: u64, cells: Vec<Value>) -> JudgedSection {
    JudgedSection {
        target: json!({"lines":{"startLine":start,"endLine":end}}),
        kind: None,
        cells: cells
            .into_iter()
            .map(|answer| Some(json!({"status":"answered","answer":answer})))
            .collect(),
    }
}

#[test]
fn noul_is_the_highest_section_and_names_its_lines() {
    let sections = [
        section(1, 10, vec![json_fixture(r#"{"noul": 0.02}"#)]),
        section(11, 20, vec![json_fixture(r#"{"noul": 0.97}"#)]),
        section(21, 30, vec![json_fixture(r#"{"noul": 0.4}"#)]),
    ];
    let answer = combine(&json_fixture(r#"{"type": "noul"}"#), &sections, 0).unwrap();
    assert_eq!(
        answer,
        json_fixture(r#"{"noul": 0.97, "lines": {"startLine": 11, "endLine": 20}}"#)
    );
}

/// An absent fact answered low in every part: the highest part's lines
/// are stated (a summary drops them), and no part is read: none is a yes.
#[test]
fn a_noul_no_states_its_highest_section_and_nothing_is_read() {
    let sections = [
        section(1, 428, vec![json_fixture(r#"{"noul": 0.02}"#)]),
        section(429, 853, vec![json_fixture(r#"{"noul": 0.01}"#)]),
        section(854, 900, vec![json_fixture(r#"{"noul": 0.49}"#)]),
    ];
    let answer = combine(&json_fixture(r#"{"type": "noul"}"#), &sections, 0).unwrap();
    assert_eq!(
        answer,
        json_fixture(r#"{"noul": 0.49, "lines": {"startLine": 854, "endLine": 900}}"#)
    );
    let row = rows(&sections);
    assert!(bands(&row).yes.is_empty(), "{row:#}");
}

/// A row over `sections` with one `noul` question, as [`answered`] builds it.
fn rows(sections: &[JudgedSection]) -> Value {
    json!({"sections": sections
        .iter()
        .map(|section| json!({"target": section.target, "answers": {"q": section.cells[0]}}))
        .collect::<Vec<_>>()})
}

/// A part's `choice` answer as the provider gives it: its label, its
/// confidence, and the model's probability of every label of `labels`,
/// the chosen one holding `confidence` and the rest sharing what is left.
fn pick(label: &str, confidence: f64, labels: &[&str]) -> Value {
    let others = labels.iter().filter(|other| **other != label).count();
    let rest = if others == 0 {
        0.0
    } else {
        (1.0 - confidence) / others as f64
    };
    let probabilities = labels
        .iter()
        .map(|other| {
            let probability = if *other == label { confidence } else { rest };
            ((*other).to_owned(), json!(probability))
        })
        .collect::<Map<_, _>>();
    json!({"choice":label,"confidence":confidence,"probabilities":probabilities})
}

/// The combined answer of a choice is the deciding part's answer: its
/// `probabilities` are the model's, never a share of the parts' votes,
/// and they agree with its `confidence`.
fn assert_decided_by(answer: &Value, deciding: &Value) {
    assert_eq!(answer["choice"], deciding["choice"], "{answer:#}");
    assert_eq!(answer["confidence"], deciding["confidence"], "{answer:#}");
    assert_eq!(
        answer["probabilities"], deciding["probabilities"],
        "{answer:#}"
    );
    let label = answer["choice"].as_str().unwrap();
    assert_eq!(
        answer["probabilities"][label], answer["confidence"],
        "the chosen label's probability is the stated confidence: {answer:#}"
    );
}

/// One section holds the evidence and the rest do not: the sections
/// that chose `unknown` abstain, so the one that knows decides, with its
/// own probabilities.
#[test]
fn one_knowing_section_is_not_outvoted_by_abstaining_ones() {
    let labels = ["rocksdb", "sqlite", "unknown"];
    let mut sections: Vec<JudgedSection> = (0..18)
        .map(|at| {
            section(
                at * 10 + 1,
                at * 10 + 10,
                vec![pick("unknown", 0.95, &labels)],
            )
        })
        .collect();
    let knowing = pick("rocksdb", 0.8, &labels);
    sections.insert(7, section(500, 520, vec![knowing.clone()]));
    let question = json_fixture(
        r#"{
            "type": "choice",
            "criteria": {
                "rocksdb": "RocksDB",
                "sqlite": "SQLite",
                "unknown": "Not defined here"
            }
        }"#,
    );
    let answer = combine(&question, &sections, 0).unwrap();
    assert_decided_by(&answer, &knowing);
    assert_eq!(
        answer["lines"],
        json_fixture(r#"{"startLine": 500, "endLine": 520}"#)
    );
}

/// Sections that give different substantive labels: the most confident
/// section decides, whatever the count, with its own probabilities.
#[test]
fn conflicting_substantive_sections_take_the_most_confident() {
    let labels = ["types", "logic", "unknown"];
    let deciding = pick("logic", 0.9, &labels);
    let sections = [
        section(1, 10, vec![pick("types", 0.6, &labels)]),
        section(11, 20, vec![deciding.clone()]),
        section(21, 30, vec![pick("types", 0.7, &labels)]),
        section(31, 40, vec![pick("unknown", 1.0, &labels)]),
    ];
    let question = json_fixture(
        r#"{
            "type": "choice",
            "criteria": {"types": "t", "logic": "l", "unknown": "u"}
        }"#,
    );
    let answer = combine(&question, &sections, 0).unwrap();
    assert_decided_by(&answer, &deciding);
    assert_eq!(
        answer["lines"],
        json_fixture(r#"{"startLine": 11, "endLine": 20}"#)
    );
}

/// Decisive parts that disagree (the measured case: three parts at 0.99,
/// 0.91 and 1.0 on three labels) keep the deciding part's probabilities:
/// a vote share (a third each) under `probabilities` contradicted its
/// confidence of 1.0.
#[test]
fn decisive_disagreeing_parts_never_state_vote_shares_as_probabilities() {
    let labels = ["crates_io", "git", "other"];
    let deciding = pick("other", 1.0, &labels);
    let sections = [
        section(1, 93, vec![pick("crates_io", 0.99, &labels)]),
        section(94, 267, vec![pick("git", 0.91, &labels)]),
        section(268, 348, vec![deciding.clone()]),
    ];
    let question = json_fixture(
        r#"{
            "type": "choice",
            "criteria": {"crates_io": "c", "git": "g", "other": "o"}
        }"#,
    );
    let answer = combine(&question, &sections, 0).unwrap();
    assert_decided_by(&answer, &deciding);
    let total: f64 = answer["probabilities"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(Value::as_f64)
        .sum();
    assert!((total - 1.0).abs() < 1e-9, "{answer:#}");
}

/// Every part abstained: the answer is `unknown`, and it opens no lines to
/// read.
#[test]
fn all_abstaining_sections_answer_unknown_without_lines() {
    let labels = ["yes", "no", "Unknown"];
    let deciding = pick("Unknown", 0.9, &labels);
    let sections = [
        section(1, 10, vec![pick("Unknown", 0.7, &labels)]),
        section(11, 20, vec![deciding.clone()]),
    ];
    let question = json_fixture(
        r#"{
            "type": "choice",
            "criteria": {"yes": "y", "no": "n", "Unknown": "u"}
        }"#,
    );
    let answer = combine(&question, &sections, 0).unwrap();
    assert_decided_by(&answer, &deciding);
    assert!(answer.get("lines").is_none());
    let row = json!({"sections": [], "answers": {"kind": answer}});
    assert!(bands(&row).yes.is_empty(), "{row:#}");
}

#[test]
fn score_is_the_highest_level_with_the_rows_legend() {
    let level =
        |score: f64| json!({"score":score,"confidence":1.0,"probabilities":{"0":0.0,"1":1.0}});
    let sections = [
        section(1, 10, vec![level(0.1)]),
        section(11, 20, vec![level(1.0)]),
    ];
    let question = json_fixture(r#"{"type": "score", "criteria": ["low", "high"]}"#);
    let answer = combine(&question, &sections, 0).unwrap();
    assert_eq!(answer["score"], 1.0);
    assert_eq!(
        answer["legend"],
        json_fixture(r#"{"0": "low", "1": "high"}"#)
    );
    assert_eq!(
        answer["lines"],
        json_fixture(r#"{"startLine": 11, "endLine": 20}"#)
    );
}

/// A failed section does not hide the others; the coverage counts it,
/// and a question no section answered has no answer.
#[test]
fn failed_sections_are_counted_and_never_answer() {
    let failed = json_fixture(
        r#"{
            "status": "error",
            "error": {"errorCode": "timeout", "error": "late"}
        }"#,
    );
    let sections = [
        section(1, 10, vec![json_fixture(r#"{"noul": 0.8}"#)]),
        JudgedSection {
            target: json!({"lines": json_fixture(r#"{"startLine": 11, "endLine": 20}"#)}),
            kind: None,
            cells: vec![Some(failed.clone())],
        },
        JudgedSection {
            target: json!({"lines": json_fixture(r#"{"startLine": 21, "endLine": 30}"#)}),
            kind: None,
            cells: vec![None],
        },
    ];
    assert_eq!(
        coverage(&sections),
        json_fixture(
            r#"{
                "totalSections": 3,
                "answered": 1,
                "error": 1,
                "unassessed": 1
            }"#
        )
    );
    let answer = combine(&json_fixture(r#"{"type": "noul"}"#), &sections, 0).unwrap();
    assert_eq!(answer["noul"], 0.8);
    let none = [JudgedSection {
        target: json!({"lines": json_fixture(r#"{"startLine": 1, "endLine": 2}"#)}),
        kind: None,
        cells: vec![Some(failed)],
    }];
    assert!(combine(&json_fixture(r#"{"type": "noul"}"#), &none, 0).is_none());
}

/// Parts fall in the band of their highest `noul`: yes at 0.7 or more, no
/// below 0.3, unsettled between; each band's parts are their own ranges
/// (adjacent ones merged), never the parts between them. A row that asks no
/// `noul` has the parts its answers name as its yes.
#[test]
fn parts_fall_in_the_documented_bands() {
    let sections = [
        section(1, 10, vec![json_fixture(r#"{"noul": 0.9}"#)]),
        section(11, 20, vec![json_fixture(r#"{"noul": 0.7}"#)]),
        section(21, 30, vec![json_fixture(r#"{"noul": 0.1}"#)]),
        section(31, 40, vec![json_fixture(r#"{"noul": 0.95}"#)]),
        section(41, 50, vec![json_fixture(r#"{"noul": 0.69}"#)]),
        section(51, 60, vec![json_fixture(r#"{"noul": 0.3}"#)]),
        section(61, 70, vec![json_fixture(r#"{"noul": 0.29}"#)]),
    ];
    let banded = bands(&rows(&sections));
    assert_eq!(banded.yes, vec![(1, 20), (31, 40)]);
    assert_eq!(banded.unsettled, vec![(41, 60)]);
    assert_eq!(banded.no, 2);
    let chosen = json_fixture(
        r#"{
            "sections": [{"target": {"lines": {"startLine": 1, "endLine": 9}}, "answers": {"kind": {"choice": "a"}}}],
            "answers": {"kind": {"choice": "a", "lines": {"startLine": 1, "endLine": 9}}}
        }"#,
    );
    assert_eq!(bands(&chosen).yes, vec![(1, 9)]);
}

#[test]
fn combined_sections_keep_the_original_cells_in_stable_rank_order() {
    let rows = super::super::rows::parse_rows(
        &[json!({
            "operation":"evaluate", "content":"input",
            "questions":{"q":{"type":"noul","instructions":"Is it?"}}
        })],
        None,
    );
    let sections = [0.2, 0.9, 0.9]
        .into_iter()
        .enumerate()
        .map(|(i, score)| {
            let line = u64::try_from(i).unwrap() + 1;
            section(line, line, vec![json!({"noul":score})])
        })
        .collect::<Vec<_>>();
    let status = sections[1].cells[0].as_ref().unwrap()["status"]
        .as_str()
        .unwrap()
        .as_ptr();
    let output = answered(&rows[0], sections).unwrap();
    let shown = output["sections"].as_array().unwrap();
    assert_eq!(
        shown
            .iter()
            .map(|part| part["target"]["lines"]["startLine"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [2, 3, 1]
    );
    assert_eq!(
        shown[0]["answers"]["q"]["status"]
            .as_str()
            .unwrap()
            .as_ptr(),
        status
    );
}

/// A row whose requests reused answers says so, and a fresh one stays silent.
#[test]
fn a_combined_row_that_reused_an_answer_warns() {
    use crate::clasify::units::UnitSpend;
    let finish = |reused_after| {
        Combined {
            output: json!({}),
            spent: Some(Spent {
                spends: vec![UnitSpend {
                    identity: None,
                    input_tokens: 0,
                    output_tokens: 0,
                    calls: 0,
                    request_ids: Vec::new(),
                    reused_after,
                }],
                refused: 0,
                price: None,
            }),
        }
        .finish()
    };
    assert!(finish(None).get("warnings").is_none());
    let reused = finish(Some(std::time::Duration::from_secs(3)));
    assert!(
        reused["warnings"].to_string().contains("reused"),
        "{reused}"
    );
}
