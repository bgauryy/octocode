//! A row that reused answers says so ([`crate::judgment::reuse`]).
use super::*;
use std::time::Duration;

fn spend(reused_after: Option<Duration>) -> UnitSpend {
    UnitSpend {
        identity: None,
        input_tokens: 0,
        output_tokens: 0,
        calls: 0,
        request_ids: Vec::new(),
        reused_after,
    }
}

#[test]
fn a_units_row_that_reused_an_answer_warns_and_a_fresh_one_does_not() {
    let row = super::source_progress::walk_row();
    let mut outcome = shape(
        &row,
        Vec::new(),
        UnitAnswers {
            answers: Vec::new(),
            spends: Vec::new(),
            refused: 0,
            model: None,
        },
    );
    outcome.spends.push(spend(None));
    let fresh = outcome.finish();
    assert!(fresh.get("warnings").is_none(), "{fresh}");

    let mut outcome = shape(
        &row,
        Vec::new(),
        UnitAnswers {
            answers: Vec::new(),
            spends: Vec::new(),
            refused: 0,
            model: None,
        },
    );
    outcome.spends.push(spend(Some(Duration::from_secs(7))));
    let reused = outcome.finish();
    assert!(
        reused["warnings"].to_string().contains("reused"),
        "{reused}"
    );
    assert_eq!(reused["usage"]["calls"], 0, "{reused}");
}

/// A reuse notice counts evaluations, one provider request's answers each,
/// never the answers it held: a packed request reused whole is one.
#[test]
fn a_reuse_notice_counts_evaluations_not_answers() {
    for count in [1_u64, 3] {
        let notice = crate::judgment::reuse::notice(count, 5).expect("a notice");
        let counted = octocode_engine::text::counted(count, "evaluation", "evaluations");
        assert!(notice.contains(&counted), "{notice}");
        assert!(!notice.contains(" answer reused"), "{notice}");
    }
    assert!(crate::judgment::reuse::notice(0, 5).is_none());
}
