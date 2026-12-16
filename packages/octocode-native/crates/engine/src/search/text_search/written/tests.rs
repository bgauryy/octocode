use super::*;

#[test]
fn a_match_takes_a_written_byte_only_when_it_overlaps_one() {
    let written = [4..8, 12..13];
    // Beside a written range on either side: the source's own bytes.
    assert!(!takes(&written, 0..4));
    assert!(!takes(&written, 8..12));
    assert!(!takes(&written, 13..20));
    // Any overlap takes it.
    assert!(takes(&written, 3..5));
    assert!(takes(&written, 7..9));
    assert!(takes(&written, 5..6));
    assert!(takes(&written, 0..20));
    assert!(takes(&written, 12..13));
    // An empty match at a written range's edge is between source bytes
    // and written ones; strictly inside, it is the written text's.
    assert!(!takes(&written, 4..4));
    assert!(!takes(&written, 8..8));
    assert!(takes(&written, 6..6));
    assert!(!takes(&[], 0..10));
}

/// Every own match, none taking a written byte, and a later match a
/// refused one covered is still found.
#[test]
fn each_own_match_skips_only_matches_that_take_written_bytes() {
    let matcher = grep_regex::RegexMatcher::new(r#"\]?";"#).expect("pattern");
    let bytes = br#"a = "[HID]"; b = "x]";"#;
    let hidden = std::iter::once(5..10).collect::<Vec<_>>();
    let mut found = Vec::new();
    each_own(&matcher, bytes, &hidden, |m| {
        found.push((m.start(), m.end()));
        true
    })
    .expect("search");
    // `]";` at 9 takes the written `]`; its `";` at 10 is the source's.
    assert_eq!(found, vec![(10, 12), (19, 22)]);
    for spelled in ["HID", r"\[", "[A-Z]{3}", r#"= "\["#] {
        let matcher = grep_regex::RegexMatcher::new(spelled).expect("pattern");
        let mut none = 0;
        each_own(&matcher, bytes, &hidden, |_| {
            none += 1;
            true
        })
        .expect("search");
        assert_eq!(none, 0, "{spelled}");
    }
    // A match that holds whatever was written counts, whole.
    for any in [r#"= ".*"; b"#, r"\S+;", ".{6}"] {
        let matcher = grep_regex::RegexMatcher::new(any).expect("pattern");
        let ours = find_all(&matcher, bytes, &hidden);
        let theirs = find_all(&matcher, bytes, &[]);
        assert_eq!(ours, theirs, "{any}");
    }
}

fn find_all(
    matcher: &grep_regex::RegexMatcher,
    bytes: &[u8],
    hidden: &[Range<usize>],
) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    each_own(matcher, bytes, hidden, |m| {
        found.push((m.start(), m.end()));
        true
    })
    .expect("search");
    found
}

#[test]
fn the_written_ranges_of_a_block_are_its_own_offsets() {
    let written = [2..6, 10..14, 30..31];
    assert_eq!(within(&written, 4..12), vec![0..2, 6..8]);
    assert_eq!(within(&written, 6..10), Vec::<Range<usize>>::new());
    assert_eq!(within(&written, 0..40), vec![2..6, 10..14, 30..31]);
}
