use super::*;

#[test]
fn marks_are_whole_keywords_signs_and_include_macros() {
    let text = "let node_type = typed; type T = u8; r#fn #x 'a include_str! fnx";
    let marks = ItemMarks::of(text);
    let at = |needle: &str| text.find(needle).unwrap_or(usize::MAX);
    let mark = |needle: &str| {
        let start = at(needle);
        marks.within(start, start + needle.len())
    };
    // Inside an identifier a keyword is no keyword.
    assert!(!mark("node_type"));
    assert!(!mark("typed"));
    assert!(!mark("fnx"));
    assert!(mark("type T"));
    assert!(mark("r#fn"));
    assert!(mark("#x"));
    assert!(mark("'a"));
    assert!(mark("include_str"));
    // A span holds a mark only when one starts in it.
    let start = at("type T");
    assert!(!marks.within(start + 1, start + 4));
    assert!(!marks.within(start, start));
}

#[test]
fn a_body_starts_at_a_block_and_ends_at_an_item() {
    assert!(body_below(false, "block"));
    assert!(body_below(true, "let_declaration"));
    assert!(!body_below(false, "let_declaration"));
    for item in [
        "struct_item",
        "enum_item",
        "impl_item",
        "declaration_list",
        "field_declaration_list",
        "enum_variant_list",
        "source_file",
    ] {
        assert!(!body_below(true, item), "{item}");
    }
}
