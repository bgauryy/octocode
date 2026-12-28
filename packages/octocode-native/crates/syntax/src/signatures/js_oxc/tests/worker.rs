//! The worker an oxc job runs on: the text is copied only to move a job to
//! the deep-stack pool.

use super::super::dialect::on_oxc_worker;
use octocode_engine::deep_stack::run_on_deep_stack;

fn text_address(content: &str) -> Option<usize> {
    on_oxc_worker(content, "a.ts", None, |text, _| Some(text.as_ptr().addr()))
}

/// Off the pool the job takes a copy of the text to the pool; on a
/// deep-stack worker (a graph scan's) it reads the caller's text in place.
#[test]
fn an_oxc_job_copies_the_text_only_to_reach_the_pool() {
    let off = String::from("let a = 1;");
    let copied = text_address(&off);
    assert!(copied.is_some(), "the job ran");
    assert_ne!(copied, Some(off.as_ptr().addr()), "off the pool: a copy");

    let in_place = run_on_deep_stack(|| {
        let text = String::from("let a = 1;");
        text_address(&text) == Some(text.as_ptr().addr())
    });
    assert!(in_place, "on a deep-stack worker: the caller's text");
}
