use super::*;
use crate::id::error_codes::{ALL, ErrorClass, class};
use crate::response::output::SharedOutput;

/// A refused call meets the same refusal until the caller's setup
/// changes: no refused-class hint tells the caller to retry it next.
#[test]
fn a_refused_class_hint_never_says_then_retry() {
    let mut checked = 0;
    for code in ALL
        .iter()
        .copied()
        .filter(|code| class(*code) == ErrorClass::Refused)
    {
        let Some(hint) = error_code_hint(&SharedOutput, code, &Value::Null) else {
            continue;
        };
        checked += 1;
        assert!(!hint.contains("then retry"), "{code:?}: {hint}");
    }
    assert!(checked > 0, "some refused code has a hint");
}

/// A missing setting says where to set it and that retrying unchanged
/// cannot succeed.
#[test]
fn a_missing_configuration_hint_says_where_and_forbids_an_unchanged_retry() {
    let hint = error_code_hint(&SharedOutput, ErrorCode::MissingConfiguration, &Value::Null)
        .expect("a hint");
    assert!(hint.contains("config --json"), "{hint}");
    assert!(hint.contains("Do not retry unchanged"), "{hint}");
    assert!(!hint.contains("then retry"), "{hint}");
}
