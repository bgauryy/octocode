//! What a preview says of its price beside the numbers.
use super::*;

/// Only a hit (a search row's `matches`) asks every question of its own
/// target and window, so only a page that lists hits bills them once per
/// question. Whole units (a listing's files, a tree's entries) share one
/// state and are billed once whatever the questions; their preview says
/// nothing of windows.
#[test]
fn only_a_page_of_hits_says_windows_bill_per_question() {
    let hits = json!({"files": [{
        "path": "src/a.ts",
        "matches": ["2:export function needleA(): number {"]
    }]});
    let listing = json!({"path": "src", "files": ["a.ts", "b.ts"], "summary": {"fileCount": 2}});
    let tree = json!({"path": "src", "entries": [{"dir": "src", "files": ["a.ts"]}]});
    let questions = 3;
    let note = hits_notice(questions, &hits).expect("a page of hits bills windows per question");
    assert!(
        note.contains(&format!("each window {questions} times")),
        "{note}"
    );
    for whole in [listing, tree] {
        assert!(hits_notice(questions, &whole).is_none(), "{whole}");
    }
    assert!(
        hits_notice(1, &hits).is_none(),
        "one question bills a window once"
    );
}
