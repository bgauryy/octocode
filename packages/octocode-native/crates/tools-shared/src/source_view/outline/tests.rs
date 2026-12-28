use super::*;

#[test]
fn markdown_without_headings_reports_no_declarations() {
    for path in ["README.md", "guide.MARKDOWN", "page.mdx"] {
        for source in ["", "Ordinary prose.\n", "```\n# Code\n```\n"] {
            let view = render_symbols_view(source, path);
            assert_eq!(
                view.outline,
                Err(OutlineUnavailable::NoDeclarations),
                "{path}: {source:?}"
            );
        }
    }
    assert_eq!(
        render_symbols_view("Ordinary prose.\n", "notes.txt").outline,
        Err(OutlineUnavailable::UnsupportedLanguage)
    );
    // A setext heading is a heading: its row states its section's span.
    assert_eq!(
        render_symbols_view("Title\n=====\n\ntext\n", "README.md").outline,
        Ok(octocode_runtime_base::response::numbered::fixture_rows(
            "1-4\t# Title"
        ))
    );
}
