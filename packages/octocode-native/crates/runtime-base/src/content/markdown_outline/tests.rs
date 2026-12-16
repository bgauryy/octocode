use super::*;
#[test]
fn headings_skip_fences_and_preserve_hierarchy() {
    let text = "# Root\n```\n## hidden\n```\n  ## Child ###\n";
    assert_eq!(
        markdown_heading_outline(text, "README.md"),
        Some("1-5\t# Root\n5\t  ## Child".to_owned())
    );
    assert_eq!(markdown_heading_outline(text, "README.txt"), None);
}

#[test]
fn indented_code_never_becomes_a_heading() {
    let text = "# Root\n    # hidden\n\t# hidden\n \t# hidden\n   # Visible\n";
    assert_eq!(
        markdown_heading_outline(text, "README.md"),
        Some("1-4\t# Root\n5\t# Visible".to_owned())
    );
    assert_eq!(
        markdown_heading_outline("    # code\n\t## code\n", "a.md"),
        None
    );
}

#[test]
fn heading_hashes_are_removed_only_from_valid_closing_sequences() {
    let text = "# C#\n# C###\n# Escaped \\#\n# Escaped \\###\n# Closed ###\n# \\# ###\n# ###\n# Escaped \\### ###\n";
    assert_eq!(
        markdown_heading_outline(text, "README.md"),
        Some(
            "1\t# C#\n2\t# C###\n3\t# Escaped \\#\n4\t# Escaped \\###\n5\t# Closed\n6\t# \\#\n7\t# (untitled heading)\n8\t# Escaped \\###"
            .to_owned()
        )
    );
}

#[test]
fn unicode_whitespace_is_heading_content_not_closing_syntax() {
    for space in ['\u{a0}', '\u{2003}'] {
        for newline in ["\n", "\r\n"] {
            let text = format!(
                "# {space}Title{space}{newline}# Title ###{space}{newline}# {space}{newline}# \tTitle ### \t{newline}"
            );
            assert_eq!(
                markdown_heading_outline(&text, "README.md"),
                Some(format!(
                    "1\t# {space}Title{space}\n2\t# Title ###{space}\n3\t# {space}\n4\t# Title"
                ))
            );
        }
    }
}

#[test]
fn fences_require_matching_long_enough_unindented_closing_runs() {
    for (marker, other) in [('`', '~'), ('~', '`')] {
        let four = marker.to_string().repeat(4);
        let text = format!(
            "# Root\n{four}text\n{}\n## Short hidden\n{}\n## Mismatch hidden\n{four}not-a-close\n## Tail hidden\n    {four}\n## Indent hidden\n{} \t\n## Visible\n",
            marker.to_string().repeat(3),
            other.to_string().repeat(4),
            marker.to_string().repeat(5),
        );
        assert_eq!(
            markdown_heading_outline(&text, "README.md"),
            Some(format!(
                "1-{last}\t# Root\n{last}\t  ## Visible",
                last = text.lines().count()
            ))
        );
    }
}

#[test]
fn backticks_in_info_prevent_only_backtick_fence_openers() {
    assert_eq!(
        markdown_heading_outline("```bad`info\n# Visible\n", "a.md"),
        Some("2\t# Visible".to_owned())
    );
    assert_eq!(
        markdown_heading_outline("~~~bad`info\n# Hidden\n~~~\n# Visible\n", "a.md"),
        Some("4\t# Visible".to_owned())
    );
}

#[test]
fn a_fence_closer_accepts_only_spaces_and_tabs_after_its_run() {
    let text = "~~~\n# Hidden\n~~~\u{a0}\n# Still hidden\n~~~ \t\n# Visible\n";
    assert_eq!(
        markdown_heading_outline(text, "a.md"),
        Some("6\t# Visible".to_owned())
    );
}

/// A setext underline (`===` level 1, `---` level 2) makes the paragraph
/// above it a heading, starting at the paragraph's first line.
#[test]
fn setext_underlines_make_the_paragraph_above_a_heading() {
    let text =
        "Title\n=====\n\nIntro.\n\nSection A\n---------\n\nText a.\n\nTwo\nlines\n---\n# ATX\n";
    let headings = markdown_headings(text, "History.md").expect("markdown");
    let found: Vec<(usize, usize, &str)> = headings
        .iter()
        .map(|heading| (heading.line, heading.level, heading.text.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (1, 1, "Title"),
            (6, 2, "Section A"),
            (11, 2, "Two lines"),
            (14, 1, "ATX")
        ]
    );
}

/// An underline-shaped line with no open paragraph above it, or under a
/// list item, block quote, table or front matter, is no heading.
#[test]
fn an_underline_without_its_own_paragraph_is_no_heading() {
    for text in [
        "Text\n\n---\n",
        "===\n",
        "- item\n---\n",
        "1. item\n---\n",
        "> quote\n---\n",
        "| a | b |\n|---|---|\n---\n",
        "Text\n- - -\n",
        "---\ntitle: x\n---\n",
        "```\ncode\n---\n```\n",
        "    code\n---\n",
    ] {
        assert_eq!(
            markdown_headings(text, "a.md").expect("markdown"),
            [],
            "{text:?}"
        );
    }
    // Front matter hides its own lines only: a heading after it counts.
    let headings = markdown_headings("---\ntitle: x\n---\nBody\n====\n", "a.md").expect("md");
    assert_eq!(headings.iter().map(|h| h.line).collect::<Vec<_>>(), [4]);
}

/// Every heading carries the last line of its section: the line before
/// the next heading of its level or higher, else the file's last line.
/// The outline states it as the row's `line-end` gutter.
#[test]
fn headings_carry_their_section_end() {
    let text = "# A\n\ntext\n\n## B\n\nb\n\nC\n===\n\nc\n# D\n";
    let headings = markdown_headings(text, "a.md").expect("markdown");
    let last = text.lines().count();
    for (at, heading) in headings.iter().enumerate() {
        let expected = headings[at + 1..]
            .iter()
            .find(|next| next.level <= heading.level)
            .map_or(last, |next| next.line - 1);
        assert_eq!(heading.end, expected, "{heading:?}");
    }
    assert_eq!(
        markdown_heading_outline(text, "a.md"),
        Some("1-8\t# A\n5-8\t  ## B\n9-12\t# C\n13\t# D".to_owned())
    );
}
