use super::budget::{SCAN_BUDGET_BYTES, ScanBudget};
use super::*;

use octocode_runtime_base::security::scan::Passthrough;

mod anchors;
mod budget;
mod declared;
mod kept;
mod listing;
mod reads;
mod whole_blob;

fn test_context() -> RequestContext {
    RequestContext::with_timeout(std::time::Duration::from_secs(30), MAX_SCAN_BYTES)
}

#[test]
fn common_goal_words_stop_after_the_first_disqualifying_line() {
    struct Repeated(std::cell::Cell<usize>);
    impl scoring::LoweredLines for Repeated {
        fn len(&self) -> usize {
            1000
        }
        fn line(&self, _: usize) -> &str {
            self.0.set(self.0.get() + 1);
            "common"
        }
    }
    let repeated = Repeated(std::cell::Cell::new(0));
    assert!(scoring::goal_terms("common", &[], &repeated).is_empty());
    assert!(
        repeated.0.get() < repeated.len(),
        "read all {} lines",
        repeated.len()
    );
}

#[test]
fn already_lowercase_ascii_borrows_the_source_line() {
    let raw = ["let value = 1", "Name", "İtem"];
    let lower = Lowered::new(&raw);
    assert_eq!(lower.line(0).as_ptr(), raw[0].as_ptr());
    assert_eq!(lower.line(1), "name");
    assert_eq!(lower.line(2), raw[2].to_lowercase());
}

#[test]
fn lazy_lowercase_agrees_with_eager_folding_in_any_order() {
    let sources = ["Title", "abc", "ΟΣ", "İ", "ßẞ", " ", ""];
    let raw = sources.into_iter().cycle().take(1025).collect::<Vec<_>>();
    let lowered = Lowered::new(&raw);
    for index in (0..raw.len()).rev().step_by(17).chain(0..raw.len()) {
        assert_eq!(lowered.line(index), raw[index].to_lowercase());
    }
}
