//! A `ranges` read of a pinned remote source that stops inside a declaration
//! names that declaration and every line of it the read left out, wherever
//! the read starts: at its head, inside it, or in an earlier declaration.
//! The related read returns exactly those lines, and its own reply, which
//! reaches the declaration's last line, discloses nothing more: following
//! the reads rebuilds each declaration once.
use super::*;

/// A TypeScript source of named declarations with their spans (name line
/// through closing line).
struct Blocks {
    text: String,
    choose: LineRange,
    second: LineRange,
    holder: LineRange,
    first: LineRange,
    other: LineRange,
}

fn declaration(lines: &mut Vec<String>, indent: &str, head: &str) -> LineRange {
    let start = lines.len() + 1;
    lines.push(format!("{indent}{head} {{"));
    for step in 0..12 {
        lines.push(format!("{indent}  step({step});"));
    }
    lines.push(format!("{indent}  return {start};"));
    lines.push(format!("{indent}}}"));
    LineRange {
        start,
        end: lines.len(),
    }
}

fn blocks() -> Blocks {
    let mut lines = vec!["declare function step(n: number): void;".to_owned()];
    let choose = declaration(&mut lines, "", "function choose(): number");
    let second = declaration(&mut lines, "", "function second(): number");
    let class_start = lines.len() + 1;
    lines.push("class Holder {".to_owned());
    let first = declaration(&mut lines, "  ", "first(): number");
    let other = declaration(&mut lines, "  ", "other(): number");
    lines.push("}".to_owned());
    let holder = LineRange {
        start: class_start,
        end: lines.len(),
    };
    lines.push("const tail = 0;".to_owned());
    Blocks {
        text: lines.iter().map(|line| format!("{line}\n")).collect(),
        choose,
        second,
        holder,
        first,
        other,
    }
}

fn read(text: &str, view: &str, ranges: &[LineRange], window: usize) -> LocalFetchResult {
    let ranges: Vec<_> = ranges
        .iter()
        .map(|range| json!({"startLine": range.start, "endLine": range.end}))
        .collect();
    fetch_window(
        text,
        &query(json!({"view": view, "ranges": ranges})),
        window,
    )
}

fn lines_of<'a>(
    ranges: impl IntoIterator<Item = &'a LineRange>,
) -> std::collections::BTreeSet<usize> {
    ranges
        .into_iter()
        .flat_map(|range| range.start..=range.end)
        .collect()
}

/// Consecutive runs of `lines`.
fn runs(lines: &std::collections::BTreeSet<usize>) -> Vec<LineRange> {
    let mut runs: Vec<LineRange> = Vec::new();
    for &line in lines {
        match runs.last_mut() {
            Some(run) if run.end + 1 == line => run.end = line,
            _ => runs.push(LineRange {
                start: line,
                end: line,
            }),
        }
    }
    runs
}

fn block_warnings(result: &LocalFetchResult) -> Vec<&String> {
    result
        .warnings
        .iter()
        .filter(|warning| warning.starts_with("Block "))
        .collect()
}

fn related(result: &LocalFetchResult) -> Option<&LocalFetchQuery> {
    result
        .next
        .as_ref()
        .and_then(|next| next.read.as_ref())
        .map(|read| &read.query)
}

/// Reads `ranges` whole and checks that exactly `cut` is disclosed: one
/// warning per declaration naming its span, and a related read of the
/// declarations' lines the read left out, which in turn discloses nothing
/// and repeats no line the first read showed.
fn assert_discloses(blocks: &Blocks, ranges: &[LineRange], cut: &[&LineRange]) {
    let first = read(&blocks.text, "content", ranges, 50_000);
    let case = format!("{ranges:?}");
    assert!(
        first
            .next
            .as_ref()
            .is_none_or(|next| next.continue_window.is_none()),
        "{case}: one page"
    );
    let warnings = block_warnings(&first);
    assert_eq!(warnings.len(), cut.len(), "{case}: {:?}", first.warnings);
    for block in cut {
        let named = format!("Block {}-{}.", block.start, block.end);
        assert!(
            warnings.iter().any(|warning| warning.starts_with(&named)),
            "{case}: {named} in {warnings:?}"
        );
    }
    let shown = lines_of(&first.source_line_ranges);
    let unread: std::collections::BTreeSet<usize> = lines_of(cut.iter().copied())
        .difference(&shown)
        .copied()
        .collect();
    let Some(rest) = related(&first) else {
        assert!(cut.is_empty(), "{case}: no related read of {cut:?}");
        return;
    };
    assert_eq!(
        local_fetch_query::line_ranges(rest),
        runs(&unread),
        "{case}"
    );
    let second = fetch_window(&blocks.text, rest, 50_000);
    let again = lines_of(&second.source_line_ranges);
    assert_eq!(
        again, unread,
        "{case}: the related read returns the unread lines"
    );
    assert!(shown.is_disjoint(&again), "{case}: no line twice");
    assert!(
        block_warnings(&second).is_empty() && related(&second).is_none(),
        "{case}: the related read ends the chain: {:?}",
        second.warnings
    );
}

#[test]
fn a_range_anywhere_in_a_declaration_discloses_its_unread_lines() {
    let b = blocks();
    let at = |start: usize, end: usize| LineRange { start, end };
    let (choose, second, first, other) = (&b.choose, &b.second, &b.first, &b.other);
    // From its head, from inside it, and up to just before its last line.
    assert_discloses(&b, &[at(choose.start, choose.start + 3)], &[choose]);
    assert_discloses(&b, &[at(choose.start + 4, choose.start + 7)], &[choose]);
    assert_discloses(&b, &[at(choose.start + 4, choose.end - 1)], &[choose]);
    // Several ranges inside one declaration.
    assert_discloses(
        &b,
        &[
            at(choose.start + 2, choose.start + 4),
            at(choose.start + 7, choose.start + 9),
        ],
        &[choose],
    );
    // A range from one declaration into the next: the one it stops inside.
    assert_discloses(&b, &[at(choose.start + 4, second.start + 3)], &[second]);
    // Inside a method: the method, not the class around it.
    assert_discloses(&b, &[at(first.start + 2, first.start + 5)], &[first]);
    assert_discloses(&b, &[at(first.start + 5, other.start + 3)], &[other]);
    // From the class head: the class it entered.
    assert_discloses(&b, &[at(b.holder.start, first.start + 2)], &[&b.holder]);
    // Two ranges in two declarations.
    assert_discloses(
        &b,
        &[
            at(choose.start + 4, choose.start + 6),
            at(second.start + 4, second.start + 6),
        ],
        &[choose, second],
    );
}

/// A read that reaches a declaration's last line discloses nothing for it:
/// that is the shape of the related read of a cut, so disclosing it would
/// send a reader back to the lines it came from.
#[test]
fn a_read_through_a_declarations_last_line_discloses_nothing() {
    let b = blocks();
    let at = |start: usize, end: usize| LineRange { start, end };
    for ranges in [
        vec![b.choose.clone()],
        vec![at(b.choose.start + 4, b.choose.end)],
        vec![at(b.choose.start + 4, b.second.end)],
        vec![at(b.first.start + 4, b.first.end)],
    ] {
        assert_discloses(&b, &ranges, &[]);
    }
}

/// A compact read of part of a declaration offers the exact read of the
/// declaration and its selection; a paged read offers only the lines
/// outside its selection, which its own pages read.
#[test]
fn compact_and_paged_reads_inside_a_declaration_offer_what_they_cannot_reach() {
    let b = blocks();
    let inside = [LineRange {
        start: b.choose.start + 4,
        end: b.choose.start + 7,
    }];
    let compact = read(&b.text, "compact", &inside, 50_000);
    let named = format!("Block {}-{}.", b.choose.start, b.choose.end);
    assert!(
        block_warnings(&compact)
            .iter()
            .any(|warning| warning.starts_with(&named)),
        "{:?}",
        compact.warnings
    );
    let exact = related(&compact).expect("the exact read");
    assert_eq!(
        local_fetch_query::line_ranges(exact),
        std::slice::from_ref(&b.choose)
    );

    let wide = [LineRange {
        start: b.choose.start + 2,
        end: b.choose.end - 1,
    }];
    let paged = read(&b.text, "content", &wide, 120);
    assert!(
        paged.pagination.as_ref().is_some_and(|page| page.has_more),
        "{paged:?}"
    );
    assert!(
        block_warnings(&paged)
            .iter()
            .any(|warning| warning.starts_with(&named)),
        "{:?}",
        paged.warnings
    );
    let outside = related(&paged).expect("the lines outside the selection");
    let selected = lines_of(&wide);
    let expected: std::collections::BTreeSet<usize> = lines_of([&b.choose])
        .difference(&selected)
        .copied()
        .collect();
    assert_eq!(local_fetch_query::line_ranges(outside), runs(&expected));
}

/// Every single range over a source with nested declarations: each related
/// read returns only lines its read did not show, and following them ends
/// within the nesting depth, never coming back to an earlier read.
#[test]
fn following_the_related_reads_of_any_range_ends() {
    let text = [
        "declare function step(n: number): void;",
        "function outer(): number {",
        "  step(0);",
        "  function inner(): number {",
        "    step(1);",
        "    step(2);",
        "    return 1;",
        "  }",
        "  step(3);",
        "  return inner();",
        "}",
        "class Holder {",
        "  first(): number {",
        "    step(4);",
        "    return 1;",
        "  }",
        "  other(): number {",
        "    step(5);",
        "    return 2;",
        "  }",
        "}",
        "const tail = 0;",
    ]
    .map(|line| format!("{line}\n"))
    .concat();
    let total = text.lines().count();
    // Two levels of declarations: a read, then at most one per level.
    let depth = 3;
    let mut offered = 0;
    for start in 1..=total {
        for end in start..=total {
            let mut q = query(json!({"view": "content",
                "ranges": [{"startLine": start, "endLine": end}]}));
            let mut seen = vec![];
            for step in 0.. {
                assert!(step < depth, "{start}-{end}: {seen:?}");
                let result = fetch_window(&text, &q, 50_000);
                let Some(next) = related(&result).cloned() else {
                    break;
                };
                let shown = lines_of(&result.source_line_ranges);
                let asked = lines_of(&local_fetch_query::line_ranges(&next));
                assert!(shown.is_disjoint(&asked), "{start}-{end}: {next:?}");
                assert!(!seen.contains(&next), "{start}-{end}: {seen:?}");
                seen.push(next.clone());
                offered += 1;
                q = next;
            }
        }
    }
    assert!(offered > 0, "the outline cuts some range");
}
