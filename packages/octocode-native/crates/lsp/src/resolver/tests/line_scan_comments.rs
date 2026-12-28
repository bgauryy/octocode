use super::{fuzzy, resolve_position_in_file_content};

/// V4: Grammarless lexical anchor scanning skips string literals, `#` and `--`
/// comments, and inline `/* ... */` comments while preserving preprocessor
/// directives, Rust attributes, and `--x`/`x--` operators.
#[test]
fn grammarless_line_scan_skips_strings_and_hash_or_sql_comments() {
    let content = "\
# target in hash comment
-- target in sql comment
let msg = \"target in double string\";
let ch = 'target in single string';
/* target in block comment */ target()
";
    let resolved =
        resolve_position_in_file_content("notes.sql", content, &fuzzy("target", Some(1)))
            .expect("anchors on real code occurrence on line 5");
    assert_eq!(resolved.found_at_line, 5);
    assert_eq!(resolved.position.line, 4);
    assert_eq!(resolved.position.character, 30);

    // Preprocessor / attribute / decrement operators stay visible as code.
    let c_like = "--counter;\n#[derive(Target)]\n";
    let dec = resolve_position_in_file_content("a.custom", c_like, &fuzzy("counter", Some(1)))
        .expect("decrement operand stays visible");
    assert_eq!(dec.found_at_line, 1);
    assert_eq!(dec.position.character, 2);

    let attr = resolve_position_in_file_content("a.custom", c_like, &fuzzy("Target", Some(2)))
        .expect("attribute stays visible");
    assert_eq!(attr.found_at_line, 2);

    // Markdown headings use `#` as heading syntax, not as a comment.
    let md = resolve_position_in_file_content("notes.md", "# title\n", &fuzzy("title", Some(1)))
        .expect("markdown heading stays visible");
    assert_eq!(md.found_at_line, 1);
    assert_eq!(md.position.character, 2);
}
