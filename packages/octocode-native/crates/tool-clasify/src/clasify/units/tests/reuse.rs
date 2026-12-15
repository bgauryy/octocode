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
