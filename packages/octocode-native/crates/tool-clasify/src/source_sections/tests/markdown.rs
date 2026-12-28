//! A document is cut at its headings: a section that fits the grain is one
//! part, a larger one exposes its subsections, and only a section that
//! alone exceeds the grain is cut, at paragraph edges. Every part inside a
//! section names its heading.
use super::*;
use octocode_tools_shared::source_view::sections::sections as outline_sections;

/// The grain these documents are cut at: several paragraphs, less than the
/// largest section.
const GRAIN: usize = 600;

fn paragraph(topic: &str, index: usize) -> String {
    format!(
        "{topic} paragraph {index} explains one point in enough words to fill a line or two of prose.\n\n"
    )
}

/// A document with a preamble, a top heading, small sections, a section
/// with subsections that does not fit the grain, a leaf section larger than
/// the grain, and a fenced block whose `#` lines are no headings.
fn document() -> String {
    let mut text = String::from(
        "Preamble line before any heading.\n\n# Guide\n\nLead text of the guide.\n\n## Install\n\n",
    );
    text.push_str(&paragraph("Install", 1));
    text.push_str("```sh\n# not a heading\nnpm install\n```\n\n");
    text.push_str("## Usage\n\nUsage lead.\n\n### Flags\n\n");
    for index in 0..4 {
        text.push_str(&paragraph("Flags", index));
    }
    text.push_str("### Output\n\n");
    for index in 0..4 {
        text.push_str(&paragraph("Output", index));
    }
    text.push_str("## Reference\n\n");
    for index in 0..20 {
        text.push_str(&paragraph("Reference", index));
    }
    text.push_str("## Limits\n\nOne short limit.\n");
    text
}

/// Each outline section's byte span, heading byte and name.
fn spans(source: &str, path: &str) -> Vec<(Range<usize>, String)> {
    let starts = octocode_engine::text::line_starts(source);
    let byte = |line: usize| starts.get(line).copied().unwrap_or(source.len());
    outline_sections(source, path)
        .expect("a Markdown path has an outline")
        .into_iter()
        .map(|section| (byte(section.line - 1)..byte(section.end), section.name))
        .collect()
}

fn chars(source: &str, range: &Range<usize>) -> usize {
    source[range.clone()].chars().count()
}

fn assert_cut_at_headings(source: &str, path: &str, parts: &[Section]) {
    assert_cut_at_headings_within(source, path, parts, GRAIN);
}

fn assert_cut_at_headings_within(source: &str, path: &str, parts: &[Section], grain: usize) {
    // Every selected byte in exactly one part.
    assert_eq!(
        parts
            .iter()
            .map(|part| &source[part.target.clone()])
            .collect::<String>(),
        source
    );
    let sections = spans(source, path);
    assert!(sections.iter().any(|(span, _)| chars(source, span) > grain));
    for (span, name) in &sections {
        // A heading never sits inside a part, unless the part holds the
        // whole section it heads.
        for part in parts {
            let inside = part.target.start < span.start && span.start < part.target.end;
            assert!(
                !inside || (part.target.start <= span.start && span.end <= part.target.end),
                "part {:?} cuts through the heading of {name:?} at {}",
                part.target,
                span.start
            );
        }
        // A section that fits the grain is never cut.
        if chars(source, span) <= grain {
            assert!(
                parts
                    .iter()
                    .any(|part| part.target.start <= span.start && span.end <= part.target.end),
                "{name:?} fits {grain} chars but no part holds it whole"
            );
        }
    }
    for part in parts {
        assert!(chars(source, &part.target) <= grain, "{:?}", part.target);
        // A part inside a section is named by the innermost section that
        // holds it.
        let holder = sections
            .iter()
            .filter(|(span, _)| span.start <= part.target.start && part.target.end <= span.end)
            .min_by_key(|(span, _)| span.len());
        if let Some((span, name)) = holder {
            if *span == part.target {
                assert_eq!(part.name.as_deref(), Some(name.as_str()));
                assert_eq!(part.kind, octocode_tools_shared::declarations::SECTION_KIND);
            } else {
                assert_eq!(
                    part.name.as_deref(),
                    Some(name.as_str()),
                    "part {:?} of {name:?}",
                    &source[part.target.clone()]
                );
            }
        }
        // A cut inside a section falls at a paragraph edge.
        let at_heading = sections
            .iter()
            .any(|(span, _)| span.start == part.target.end);
        if part.target.end < source.len() && !at_heading {
            assert!(
                source[..part.target.end].ends_with("\n\n"),
                "cut at {} is no paragraph edge: {:?}",
                part.target.end,
                &source[part.target.clone()]
            );
        }
    }
}

#[test]
fn markdown_is_cut_at_headings_and_every_part_names_its_heading() {
    let source = document();
    let parts = plan(
        &source,
        Path::new("guide.md"),
        std::slice::from_ref(&(0..source.len())),
        GRAIN,
    );
    assert_cut_at_headings(&source, "guide.md", &parts);
    // The fenced `#` line stays inside its section.
    let fenced = source.find("# not a heading").unwrap();
    let holder = parts
        .iter()
        .find(|part| part.target.contains(&fenced))
        .unwrap();
    assert_eq!(holder.name.as_deref(), Some("Install"));
    // The over-size leaf section is cut, and only at paragraph edges.
    let reference = parts
        .iter()
        .filter(|part| part.name.as_deref() == Some("Reference"))
        .count();
    assert!(reference > 1, "{reference}");
}

/// A rendered page (headings as `#` marks) is outlined as Markdown when its
/// plan names it so ([`PAGE_OUTLINE`]).
#[test]
fn a_rendered_page_is_cut_at_its_headings() {
    let source = document();
    let parts = plan(
        &source,
        Path::new(PAGE_OUTLINE),
        std::slice::from_ref(&(0..source.len())),
        GRAIN,
    );
    assert_cut_at_headings(&source, PAGE_OUTLINE, &parts);
}

/// Merged pages join whole parts: every page ends where a part of the
/// same grain ends, so a page is cut at headings as its parts are.
#[test]
fn grouped_markdown_pages_keep_heading_boundaries() {
    let source = document();
    let grain = GRAIN * super::super::grouped::PAGE_SHARE;
    let whole = 0..source.len();
    let mut pages = Vec::new();
    let complete = visit_grouped(
        &source,
        Path::new("guide.md"),
        std::slice::from_ref(&whole),
        grain,
        |page| {
            pages.push(page);
            Ok::<_, ()>(true)
        },
    );
    assert_eq!(complete, Ok(true));
    let parts = plan(
        &source,
        Path::new("guide.md"),
        std::slice::from_ref(&whole),
        grain,
    );
    assert_cut_at_headings_within(&source, "guide.md", &parts, grain);
    for page in &pages {
        assert!(
            parts.iter().any(|part| part.target.end == page.target.end),
            "page {:?} ends inside a part",
            page.target
        );
    }
    assert!(pages.len() < parts.len(), "{} pages", pages.len());
}
