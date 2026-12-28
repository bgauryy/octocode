//! What validation refuses of a request, kept while one call is read or its
//! refusal is written. Both try candidate requests (a field in another place,
//! another operation, a row without a field) and come back to the same ones:
//! a `startLine` sent outside its `ranges` asked about 6 requests 60 times.
use std::{cell::RefCell, collections::HashMap, rc::Rc};

use serde_json::Value;

use super::{BatchIssues, ContractValidationError, validate_batch};
use crate::contracts::text_query::Caller;

#[derive(Default)]
struct Answers {
    /// The [`Keeping`] guards alive on this thread.
    keeping: usize,
    /// Each request by tool and text: its fields' order decides the order of
    /// its issues.
    kept: HashMap<String, Option<Rc<BatchIssues>>>,
}

thread_local! {
    static ANSWERS: RefCell<Answers> = RefCell::default();
}

/// Keeps this thread's [`refused`] answers until the outermost one drops
/// (panic-safe), so no answer outlives the call it was asked for.
pub(crate) struct Keeping;

impl Keeping {
    pub(crate) fn enter() -> Self {
        ANSWERS.with_borrow_mut(|answers| answers.keeping += 1);
        Self
    }
}

impl Drop for Keeping {
    fn drop(&mut self) {
        ANSWERS.with_borrow_mut(|answers| {
            answers.keeping -= 1;
            if answers.keeping == 0 {
                answers.kept = HashMap::new();
            }
        });
    }
}

/// What validation refuses of `request`, as this process wrote it; `None` when
/// the contract itself fails.
pub(crate) fn refused(tool_name: &str, request: &Value) -> Option<Rc<BatchIssues>> {
    let validated = || {
        validate_batch(tool_name, request.clone(), Caller::Internal)
            .ok()
            .map(|(_, issues)| Rc::new(issues))
    };
    if ANSWERS.with_borrow(|answers| answers.keeping == 0) {
        return validated();
    }
    let asked = format!("{tool_name} {request}");
    if let Some(known) = ANSWERS.with_borrow(|answers| answers.kept.get(&asked).cloned()) {
        return known;
    }
    let answer = validated();
    ANSWERS.with_borrow_mut(|answers| answers.kept.insert(asked, answer.clone()));
    answer
}

/// [`validate`](super::validate) of a request whose filled-in value nobody
/// reads, from the kept answers.
pub(super) fn check(tool_name: &str, request: &Value) -> Result<(), ContractValidationError> {
    match refused(tool_name, request) {
        Some(issues) => issues.verdict(),
        None => super::validate(tool_name, request.clone()).map(drop),
    }
}

#[cfg(test)]
thread_local! {
    /// The requests [`validate_batch`] checks, while a test asks for them.
    static CHECKED: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn record_checked(tool_name: &str, request: &Value) {
    CHECKED.with_borrow_mut(|checked| {
        if let Some(checked) = checked {
            checked.push(format!("{tool_name} {request}"));
        }
    });
}

/// Every request `work` had validated on this thread, in order.
#[cfg(test)]
pub(crate) fn checked_by<T>(work: impl FnOnce() -> T) -> (T, Vec<String>) {
    CHECKED.with_borrow_mut(|checked| *checked = Some(Vec::new()));
    let made = work();
    let checked = CHECKED.with_borrow_mut(Option::take).unwrap_or_default();
    (made, checked)
}
