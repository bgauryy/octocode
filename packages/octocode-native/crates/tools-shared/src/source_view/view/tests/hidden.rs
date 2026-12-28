//! A page of a read that shows invisible characters carries one warning
//! naming their kinds and source lines; the text itself stays exact.
use super::*;

const EVIL: &str =
    "const a = 1;\nconst b = \"x\u{202E}y\";\nconst c = 3;\nconst d = \"z\u{200B}w\";\n";

#[test]
fn bidi_and_zero_width_characters_warn_in_every_view_and_leave_the_text_exact() {
    for view in ["content", "compact", "auto"] {
        let result = fetch_window(EVIL, &query(json!({"view": view})), 50_000);
        let warning = result
            .warnings
            .iter()
            .find(|warning| warning.contains("Hidden characters"))
            .unwrap_or_else(|| panic!("{view}: {result:?}"));
        assert!(
            warning.contains("at 2") && warning.contains("at 4"),
            "{view}: {warning}"
        );
        let shown = result.content.as_deref().expect("content");
        assert!(
            shown.contains('\u{202E}') && shown.contains('\u{200B}'),
            "{view}"
        );
        assert!(warning.chars().all(|c| c != '\u{202E}' && c != '\u{200B}'));
    }
}

#[test]
fn a_range_read_numbers_the_lines_it_shows() {
    let q = query(json!({"ranges": [{"startLine": 4, "endLine": 4}]}));
    let result = fetch_window(EVIL, &q, 50_000);
    let warning = result.warnings.join(" ");
    assert!(warning.contains("zero-width characters at 4"), "{warning}");
    assert!(!warning.contains("bidirectional"), "{warning}");
}

/// The gap marker between two windows is no source line: the lines after it
/// keep their own numbers, in every view.
#[test]
fn a_line_after_a_gap_keeps_its_number() {
    let source = format!("{EVIL}const e = 5;\nconst f = 6;\nconst g = \"q\u{2060}r\";\n");
    for view in ["content", "compact", "auto"] {
        let q = query(json!({"view": view, "ranges": [
            {"startLine": 1, "endLine": 1}, {"startLine": 4, "endLine": 4},
            {"startLine": 7, "endLine": 7}
        ]}));
        let warning = fetch_window(&source, &q, 50_000).warnings.join(" ");
        assert!(
            warning.contains("zero-width characters at 4, 7."),
            "{view}: {warning}"
        );
    }
}

#[test]
fn clean_and_emoji_text_adds_no_warning() {
    let source = "plain\nfamily 👨\u{200D}👩\u{200D}👧 \u{2764}\u{FE0F}\n🇯🇵\n";
    let result = fetch_window(source, &query(json!({})), 50_000);
    assert!(result.warnings.is_empty(), "{result:?}");
}
