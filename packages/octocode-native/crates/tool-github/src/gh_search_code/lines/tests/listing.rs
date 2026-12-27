//! Complete hit lines: numbering, Unicode, selection and sanitizing.
use super::*;
use octocode_runtime_base::response::numbered::{fixture_rows, numbered_row};

mod context_windows;
mod indentation;

#[test]
fn every_keyword_line_is_numbered_case_insensitively() {
    let text = "import x\nawait Wrap_App(app)\nother\n    await wrap_app(s)\n";
    let hits = scan(
        text.as_bytes(),
        "a.py",
        &["wrap_app".into()],
        "",
        Window::default(),
        &Passthrough,
    );
    assert_eq!(
        hits,
        FileHits::Lines {
            lines: vec![
                fixture_rows("2\tawait Wrap_App(app)"),
                fixture_rows("4\tawait wrap_app(s)")
            ],
            matched: vec![2, 4],
            subsets: Box::default(),
            best: 2,
            total: 2,
            line_count: 4,
            declared: Vec::new(),
            redacted: 0,
        }
    );
    assert_eq!(
        scan(
            text.as_bytes(),
            "a.py",
            &["absent".into()],
            "",
            Window::default(),
            &Passthrough
        ),
        FileHits::Unmatched
    );
    assert_eq!(
        scan(
            b"bin\0ary needle",
            "a.bin",
            &["needle".into()],
            "",
            Window::default(),
            &Passthrough
        ),
        FileHits::Unavailable
    );
    // A NUL past the first 8 KiB is binary too (the whole-file rule).
    let mut late_nul = "a\n".repeat(5_000).into_bytes();
    late_nul.extend_from_slice(b"needle\0");
    assert_eq!(
        scan(
            &late_nul,
            "a.bin",
            &["needle".into()],
            "",
            Window::default(),
            &Passthrough
        ),
        FileHits::Unavailable
    );
}

/// GitHub file bytes read as local files do: a BOM-marked UTF-16 file is
/// text and is scanned, its lines numbered from 1.
#[test]
fn a_utf16_file_scans_like_a_local_read() {
    let utf16: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain(
            "first\nthe needle\n"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        )
        .collect();
    match scan(
        &utf16,
        "a.txt",
        &["needle".into()],
        "",
        Window::default(),
        &Passthrough,
    ) {
        FileHits::Lines { matched, lines, .. } => {
            assert_eq!(matched.first(), Some(&2));
            assert!(
                lines.iter().any(|line| line.contains("the needle")),
                "{lines:?}"
            );
        }
        other => panic!("scanned as text: {other:?}"),
    }
}

/// Multiple keywords retain every matching source line, including partial keyword matches.
#[test]
fn all_keyword_lines_are_listed_in_source_order() {
    let keywords = ["octocode".to_owned(), "mcp".to_owned()];
    let text = "# Octocode\nOctocode MCP server\nmcp only\noctocode only\nthe octocode mcp tools\n";
    let FileHits::Lines { lines, total, .. } = scan(
        text.as_bytes(),
        "README.md",
        &keywords,
        "",
        Window::default(),
        &Passthrough,
    ) else {
        panic!("hit");
    };
    assert_eq!(
        lines,
        text.lines()
            .enumerate()
            .map(|(i, line)| fixture_rows(&format!("{}\t{line}", i + 1)))
            .collect::<Vec<_>>()
    );
    assert_eq!(total, 5);
    let spread = "octocode one\noctocode two\nmcp three\nmcp four\n";
    let FileHits::Lines { lines, total, .. } = scan(
        spread.as_bytes(),
        "a.md",
        &keywords,
        "",
        Window::default(),
        &Passthrough,
    ) else {
        panic!("hit");
    };
    // Anchoring the optional read does not change which hit lines are returned.
    assert_eq!(
        lines,
        spread
            .lines()
            .enumerate()
            .map(|(i, line)| fixture_rows(&format!("{}\t{line}", i + 1)))
            .collect::<Vec<_>>()
    );
    assert_eq!(total, 4);
}

/// A hit line whose lowercase form moves char boundaries, even at an
/// equal byte length, lists verbatim rather than panicking.
#[test]
fn hit_lines_that_lowercase_to_other_boundaries_list_verbatim() {
    let lines = |text: &str, keyword: &str| match scan(
        text.as_bytes(),
        "a.js",
        &[keyword.into()],
        "",
        Window::default(),
        &Passthrough,
    ) {
        FileHits::Lines { lines, .. } => lines,
        other => panic!("{other:?}"),
    };
    let text = "const s = \"İéxẞ\";\n";
    assert_eq!(text.len(), text.to_lowercase().len());
    assert_eq!(lines(text, "éx"), [fixture_rows("1\tconst s = \"İéxẞ\";")]);
    assert_eq!(lines(text, "ẞ"), [fixture_rows("1\tconst s = \"İéxẞ\";")]);
    assert_eq!(
        lines("x = \"STRAẞE\"\n", "straße"),
        [fixture_rows("1\tx = \"STRAẞE\"")]
    );
    for prefix in ["İ", "ẞ", "e\u{301}", "👍🏽"] {
        let line = format!("{}needle{}", prefix.repeat(300), "b".repeat(300));
        let shown = &lines(&line, "needle")[0];
        assert_eq!(shown, &fixture_rows(&format!("1\t{line}")), "{prefix}");
        assert!(shown.contains("needle"), "{prefix}: {shown}");
    }
}

#[test]
fn many_hits_are_all_retained() {
    let text = "needle\n".repeat(30);
    let FileHits::Lines {
        lines,
        total,
        matched,
        ..
    } = scan(
        text.as_bytes(),
        "a.rs",
        &["needle".into()],
        "",
        Window::default(),
        &Passthrough,
    )
    else {
        panic!("hit");
    };
    assert_eq!(lines.len(), total);
    assert_eq!(total, 30);
    assert_eq!(matched.last(), Some(&30));
}

/// A long hit line is sanitized whole, including a secret far from the keyword.
#[test]
fn a_complete_long_line_never_shows_a_secret() {
    let secret = format!("ghp_{}", "Zq7".repeat(12));
    let security = octocode_runtime_base::security::ContentSecurity::new();
    for gap in 0..8 {
        let line = format!(
            "{}const t = \"{secret}\";{}needle{}",
            "a".repeat(300),
            " ".repeat(gap),
            "b".repeat(300)
        );
        let FileHits::Lines { lines, .. } = scan(
            line.as_bytes(),
            "a.js",
            &["needle".into()],
            "",
            Window::default(),
            &security,
        ) else {
            panic!("hit");
        };
        let shown = lines.join("\n");
        assert!(shown.contains("needle"), "{shown}");
        assert!(!shown.contains(&secret[8..28]), "gap {gap}: {shown}");
    }
}

/// A hit line longer than a byte page is listed as the window of it around
/// its hit ([`MATCH_MARGIN`] bytes each side, on character boundaries),
/// stating the hit's UTF-16 column, as a localSearch hit states its own
/// (`col` has one meaning in every hit string); the row's read reads the
/// line on from the file byte its window starts at (`windowed`).
#[test]
fn a_long_unicode_hit_line_is_listed_as_its_window_with_its_column() {
    use octocode_tools_shared::source_view::extraction::MATCH_MARGIN;
    let line = format!("{}needle{} END", "λ🦀 ".repeat(1000), " x".repeat(300));
    assert!(line.len() > octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE);
    let FileHits::Lines { lines, subsets, .. } = scan(
        line.as_bytes(),
        "a.js",
        &["needle".into()],
        "",
        Window::default(),
        &Passthrough,
    ) else {
        panic!("hit")
    };
    let hit = line.find("needle").expect("the hit");
    let from = line.floor_char_boundary(hit - MATCH_MARGIN);
    let to = line.ceil_char_boundary(hit + "needle".len() + MATCH_MARGIN);
    let column = line[..hit].encode_utf16().count() + 1;
    assert_eq!(
        lines,
        vec![fixture_rows(&format!(
            "1\t{} (col {column})",
            &line[from..to]
        ))]
    );
    assert_eq!(
        subsets.windowed,
        vec![super::super::Windowed {
            line: 1,
            from: Some(from as u64),
        }]
    );
}

#[test]
fn every_keyword_hit_reaches_response_pagination_once() {
    let text = "alpha\nalpha beta\nbeta\n".repeat(9);
    let FileHits::Lines { lines, total, .. } = scan(
        text.as_bytes(),
        "a.txt",
        &["alpha".into(), "beta".into()],
        "",
        Window::default(),
        &Passthrough,
    ) else {
        panic!("hits")
    };
    let expected = text
        .lines()
        .enumerate()
        .map(|(i, line)| fixture_rows(&format!("{}\t{line}", i + 1)))
        .collect::<Vec<_>>();
    assert_eq!(total, expected.len());
    assert_eq!(lines, expected);
}

/// A listing counts the secret-shaped values it shows as placeholders, so the
/// row can say its lines are not verbatim; a placeholder the source spells
/// itself is verbatim and not counted.
#[test]
fn a_listing_counts_the_values_it_redacted() {
    let security = octocode_runtime_base::security::ContentSecurity::new();
    let text = format!(
        "needle = 1\ntoken = \"ghp_{}\" # needle\nliteral [REDACTED-X] needle\n",
        "Zq7".repeat(12)
    );
    let FileHits::Lines {
        lines, redacted, ..
    } = scan(
        text.as_bytes(),
        "a.js",
        &["needle".into()],
        "",
        Window::default(),
        &security,
    )
    else {
        panic!("hit");
    };
    assert_eq!(redacted, 1, "{lines:?}");
}
