use super::*;

fn warn(text: &str) -> Option<String> {
    warning(text.lines().enumerate().map(|(i, row)| (None, i + 1, row)))
}

#[test]
fn clean_text_and_ordinary_emoji_do_not_warn() {
    for text in [
        "plain ascii\nline two\n",
        "café naïve — “quotes” 日本語\n",
        "family 👨\u{200D}👩\u{200D}👧\u{200D}👦 here\n",
        "heart \u{2764}\u{FE0F} and 👍🏽\n",
        "flags 🇫🇷 🇯🇵 and 🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}\n",
        "\u{FEFF}starts with a byte order mark\n",
        "क्\u{200D}ष and می\u{200C}خواهم\n",
    ] {
        assert_eq!(warn(text), None, "{text:?}");
    }
}

#[test]
fn each_kind_warns_once_with_its_lines_and_no_raw_characters() {
    let text = "ok\nbidi \u{202E}evil\nzero\u{200B}width\nok\ntag \u{E0041}\u{E0042}\nlate\u{FEFF}bom\nbare\u{200D}join\n";
    let warning = warn(text).expect("warns");
    assert!(warning.contains("bidi") && warning.contains("zero-width") && warning.contains("tag"));
    for line in ["2", "3", "5", "6", "7"] {
        assert!(warning.contains(line), "{line}: {warning}");
    }
    assert!(
        warning.chars().all(|c| !is_hidden_range(c)),
        "raw hidden character in {warning:?}"
    );
    assert_eq!(warning.matches("Hidden characters").count(), 1);
}

#[test]
fn a_byte_order_mark_only_at_the_start_of_the_file_is_fine() {
    let bom = "\u{FEFF}x\n";
    assert_eq!(warning([(None, 1usize, bom)].into_iter()), None);
    assert!(warning([(None, 2usize, bom)].into_iter()).is_some());
}

#[test]
fn many_lines_are_capped_with_a_count_and_files_are_named() {
    let rows: Vec<String> = (0..50).map(|n| format!("a\u{200B}b{n}")).collect();
    let warning = warning(
        rows.iter()
            .enumerate()
            .map(|(i, row)| (Some("src/a.rs"), i + 1, row.as_str())),
    )
    .expect("warns");
    assert!(warning.contains("src/a.rs:1"), "{warning}");
    assert!(warning.contains("50"), "the count: {warning}");
    assert!(warning.len() < 600, "capped: {}", warning.len());
}

fn is_hidden_range(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}' | '\u{E0000}'..='\u{E007F}')
}
