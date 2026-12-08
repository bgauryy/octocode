use super::*;

#[test]
fn buffer_find_maps_utf8_byte_spans_to_char_indices_and_steps() {
    let text = "const café = 1;\nconst café_2 = café;\n";
    let mut find = BufferFindState::default();
    find.open_bar(true, Some("café".into()));
    find.query.whole_word = true;
    find.refresh(text, 7);
    assert_eq!(find.matches.len(), 2);
    find.step_match(true);
    assert_eq!(find.active, 1);
    find.step_match(true);
    assert_eq!(find.active, 0);
}
