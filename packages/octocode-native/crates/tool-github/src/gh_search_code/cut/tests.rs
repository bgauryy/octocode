//! A cut row and its `readHits` read list every line of the file's listing
//! exactly once, whatever the run, the context and the hit spacing.
use super::*;
use crate::gh_search_code::leads::unlisted_read;
use crate::gh_search_code::lines::scan;
use octocode_contract_types::{GhGetFileContentQuery, GhSearchCodeQuery};
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::security::scan::Passthrough;
use octocode_tools_shared::source_view::local_query::local_query;
use octocode_tools_shared::source_view::{SourceFacts, process_fetched_content};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

/// A file holding `keyword` on the lines `hits` names, filler elsewhere.
fn body(lines: u32, hits: &[u32], keyword: &str) -> String {
    (1..=lines)
        .map(|line| {
            if hits.contains(&line) {
                format!("let at_{line} = {keyword}({line});\n")
            } else {
                format!("let other_{line} = {line};\n")
            }
        })
        .collect()
}

/// The source lines a numbered listing shows.
fn numbers(lines: &[String]) -> BTreeSet<u32> {
    lines.iter().map(|line| number(line)).collect()
}

/// The lines `read` (a ghGetFileContent read) lists of `text`, as the
/// shared source view serves it, and the hit lines among them.
fn read_lines(read: &GhGetFileContentQuery, text: &str) -> (BTreeSet<u32>, BTreeSet<u32>) {
    let read = &serde_json::to_value(read).expect("a read row");
    octocode_runtime_base::contracts::validate_saved(
        "ghGetFileContent",
        json!({"queries": [read]}),
    )
    .unwrap_or_else(|error| panic!("an executable read: {error:?}: {read}"));
    let query: GhGetFileContentQuery =
        serde_json::from_value(read.clone()).expect("an executable read");
    let page = process_fetched_content(
        &local_query(&query).expect("local query"),
        text.as_bytes(),
        Path::new("src/hits.rs"),
        &SourceFacts {
            window: Some(1 << 20),
            beside: 0,
            interior: false,
            byte_origin: None,
            file_lines: None,
            local_file: false,
        },
        &Passthrough,
        &NeverCancel,
    );
    assert!(page.error_code.is_none(), "{:?}: {read}", page.error);
    assert!(
        page.next
            .as_ref()
            .is_none_or(|next| next.continue_window.is_none()),
        "one page: {read}"
    );
    let shown = page
        .source_line_ranges
        .iter()
        .flat_map(|range| range.start..=range.end)
        .map(|line| u32::try_from(line).expect("line"))
        .collect();
    let hits = page
        .matched_lines
        .iter()
        .map(|&line| u32::try_from(line).expect("line"))
        .collect();
    (shown, hits)
}

#[test]
fn every_run_and_its_read_list_each_line_once() {
    let line_count = 60;
    let layouts: [&[u32]; 4] = [
        &[3, 6, 9, 12, 30, 31, 32, 50, 58],
        &[1, 2, 3, 4, 5, 6],
        &[10, 20, 30, 40, 50, 60],
        &[2, 4, 5, 9, 15, 16, 22, 59, 60],
    ];
    let keyword = "Needle";
    let row = json!({"owner": "a", "repo": "b", "path": "src/hits.rs"});
    let row = row.as_object().expect("row");
    for hits in layouts {
        let text = body(line_count, hits, keyword);
        for (before, after) in [(0, 0), (1, 1), (2, 0), (0, 3), (5, 5)] {
            let window = Window { before, after };
            let query: GhSearchCodeQuery = serde_json::from_value(json!({
                "owner": "a", "repo": "b", "keywords": [keyword],
                "contextLines": {"before": before, "after": after}
            }))
            .expect("query");
            let whole = scan(
                text.as_bytes(),
                "src/hits.rs",
                &[keyword.to_owned()],
                "",
                window,
                &Passthrough,
            );
            let FileHits::Lines { lines, matched, .. } = &whole else {
                panic!("hits: {whole:?}");
            };
            assert_eq!(matched, hits);
            let listing = numbers(lines);
            for start in 0..hits.len() {
                for end in start + 1..=hits.len() {
                    let cut = Cut::run(start, end);
                    let label = format!("{hits:?} {window:?} {start}..{end}");
                    let Some((listed, unlisted)) = cut.apply(&whole, window) else {
                        assert!(
                            start == 0 && end == hits.len(),
                            "{label}: only a whole run lists all"
                        );
                        continue;
                    };
                    let FileHits::Lines {
                        lines: shown,
                        matched: shown_hits,
                        ..
                    } = &listed
                    else {
                        panic!("{label}: a cut lists lines");
                    };
                    assert_eq!(shown_hits.as_slice(), &hits[start..end], "{label}");
                    let read = unlisted_read(&query, row, SHA, &unlisted).expect("read");
                    assert_eq!(
                        serde_json::to_value(&read).expect("row")["ref"],
                        SHA,
                        "{label}"
                    );
                    let (rest, rest_hits) = read_lines(&read, &text);
                    let shown = numbers(shown);
                    assert!(shown.is_disjoint(&rest), "{label}: {shown:?} and {rest:?}");
                    assert_eq!(
                        shown.union(&rest).copied().collect::<BTreeSet<_>>(),
                        listing,
                        "{label}: every listed line, once"
                    );
                    let unlisted_hits = hits
                        .iter()
                        .filter(|hit| !shown_hits.contains(hit))
                        .copied()
                        .collect::<BTreeSet<_>>();
                    assert_eq!(rest_hits, unlisted_hits, "{label}: the read's hits");
                }
            }
        }
    }
}

/// A run keeps the anchor hit and holds the hits it was asked for.
#[test]
fn a_run_holds_its_count_and_the_anchor() {
    let matched = [2, 5, 9, 14, 20, 27, 35];
    for best in matched {
        for count in 1..=matched.len() {
            let cut = Cut::around(&matched, best, count);
            assert_eq!(cut.end - cut.start, count, "{best} {count}");
            assert!(
                matched[cut.start..cut.end].contains(&best),
                "{best} {count}: {cut:?}"
            );
            // A run that holds the anchor from the start lists the start.
            let anchor = matched.iter().position(|&hit| hit == best).unwrap_or(0);
            if anchor < count {
                assert_eq!(cut.start, 0, "{best} {count}");
            }
        }
    }
}

/// With several keywords, a cut of any size lists the hits holding every
/// keyword before any holding only some (a run of them around the anchor,
/// then all of them and some of the rest), and its read lists every other
/// line of the file's listing once, whatever the context.
#[test]
fn a_ranked_cut_lists_every_term_hits_first_and_its_read_the_rest_once() {
    let line_count = 60;
    // Each hit's line, and whether it holds both keywords.
    let layouts: [&[(u32, bool)]; 4] = [
        &[
            (3, false),
            (6, true),
            (9, false),
            (12, false),
            (30, true),
            (31, false),
            (32, true),
            (50, false),
            (58, true),
        ],
        &[
            (1, false),
            (2, true),
            (3, false),
            (4, true),
            (5, false),
            (6, false),
        ],
        &[
            (10, true),
            (20, false),
            (30, false),
            (40, false),
            (50, false),
            (60, true),
        ],
        &[
            (2, true),
            (4, false),
            (5, true),
            (9, false),
            (15, true),
            (16, false),
            (22, true),
            (59, false),
            (60, true),
        ],
    ];
    let keywords = ["Alpha".to_owned(), "Beta".to_owned()];
    let row = json!({"owner": "a", "repo": "b", "path": "src/hits.rs"});
    let row = row.as_object().expect("row");
    for layout in layouts {
        let text = (1..=line_count)
            .map(|line| match layout.iter().find(|(hit, _)| *hit == line) {
                Some((_, true)) => format!("let at_{line} = Alpha(Beta({line}));\n"),
                Some(_) if line % 2 == 0 => format!("let at_{line} = Alpha({line});\n"),
                Some(_) => format!("let at_{line} = Beta({line});\n"),
                None => format!("let other_{line} = {line};\n"),
            })
            .collect::<String>();
        let hits = layout.iter().map(|(hit, _)| *hit).collect::<Vec<_>>();
        let all_every = layout
            .iter()
            .filter(|(_, every)| *every)
            .map(|(hit, _)| *hit)
            .collect::<BTreeSet<_>>();
        for (before, after) in [(0, 0), (1, 1), (2, 0), (0, 3), (5, 5)] {
            let window = Window { before, after };
            let query: GhSearchCodeQuery = serde_json::from_value(json!({
                "owner": "a", "repo": "b", "keywords": keywords,
                "contextLines": {"before": before, "after": after}
            }))
            .expect("query");
            let whole = scan(
                text.as_bytes(),
                "src/hits.rs",
                &keywords,
                "",
                window,
                &Passthrough,
            );
            let FileHits::Lines {
                lines,
                matched,
                subsets,
                best,
                ..
            } = &whole
            else {
                panic!("hits: {whole:?}");
            };
            let partial = &subsets.partial;
            assert_eq!(matched, &hits);
            assert_eq!(
                partial.iter().copied().collect::<BTreeSet<_>>(),
                hits.iter()
                    .copied()
                    .filter(|hit| !all_every.contains(hit))
                    .collect::<BTreeSet<_>>(),
                "{layout:?}: the hits holding only some keywords"
            );
            assert!(all_every.contains(best), "{layout:?}: anchored on {best}");
            let listing = numbers(lines);
            let ranked = Ranked::new(matched, partial, *best);
            for count in 1..hits.len() {
                let label = format!("{layout:?} {window:?} {count}");
                let cut = ranked.cut(count);
                let (listed, unlisted) = cut
                    .apply(&whole, window)
                    .unwrap_or_else(|| panic!("{label}: a cut lists part"));
                let FileHits::Lines {
                    lines: shown,
                    matched: shown_hits,
                    subsets: shown_subsets,
                    ..
                } = &listed
                else {
                    panic!("{label}: a cut lists lines");
                };
                let shown_partial = &shown_subsets.partial;
                assert_eq!(shown_hits.len(), count, "{label}: {cut:?}");
                let shown_every = shown_hits
                    .iter()
                    .copied()
                    .filter(|hit| all_every.contains(hit))
                    .collect::<BTreeSet<_>>();
                if count <= all_every.len() {
                    assert_eq!(shown_every.len(), count, "{label}: every-term hits only");
                } else {
                    assert_eq!(shown_every, all_every, "{label}: every-term hits first");
                }
                assert!(
                    shown_hits.contains(best),
                    "{label}: the anchor stays listed"
                );
                assert_eq!(
                    shown_partial,
                    &shown_hits
                        .iter()
                        .copied()
                        .filter(|hit| partial.contains(hit))
                        .collect::<Vec<_>>(),
                    "{label}"
                );
                let read = unlisted_read(&query, row, SHA, &unlisted).expect("read");
                let (rest, rest_hits) = read_lines(&read, &text);
                let shown = numbers(shown);
                assert!(shown.is_disjoint(&rest), "{label}: {shown:?} and {rest:?}");
                assert_eq!(
                    shown.union(&rest).copied().collect::<BTreeSet<_>>(),
                    listing,
                    "{label}: every listed line, once"
                );
                let unlisted_hits = hits
                    .iter()
                    .filter(|hit| !shown_hits.contains(hit))
                    .copied()
                    .collect::<BTreeSet<_>>();
                assert_eq!(rest_hits, unlisted_hits, "{label}: the read's hits");
            }
        }
    }
}

#[test]
fn indexed_segments_match_per_hit_membership_for_every_layout() {
    for total in 1..=8 {
        let matched: Vec<u32> = (1..=total).collect();
        for mask in 0..(1 << total) {
            let partial = matched
                .iter()
                .copied()
                .filter(|&line| mask & (1 << (line - 1)) != 0)
                .collect::<Vec<_>>();
            let index = HitRuns::new(&matched, &partial);
            for &anchor in &matched {
                let ranked = Ranked::new(&matched, &partial, anchor);
                for count in 1..=matched.len() {
                    let cut = ranked.cut(count);
                    let expected = matched
                        .iter()
                        .enumerate()
                        .filter_map(|(at, line)| {
                            let inside = (cut.start..cut.end).contains(&at);
                            let every = !partial.contains(line);
                            match cut.keep {
                                Keep::Run => inside,
                                Keep::Every => inside && every,
                                Keep::EveryAnd => inside || every,
                            }
                            .then_some(at)
                        })
                        .collect::<Vec<_>>();
                    let actual = index.segments(cut).expect("at most four runs");
                    assert!(actual.windows(2).all(|pair| pair[0].end < pair[1].start));
                    assert_eq!(actual.into_iter().flatten().collect::<Vec<_>>(), expected);
                }
            }
        }
    }
}

#[test]
fn fragmented_candidates_exceeding_the_read_contract_are_skipped_whole() {
    let end = 2 * MAX_RANGES + 3;
    let index = HitRuns((0..end).step_by(2).map(|hit| hit..hit + 1).collect());
    assert!(
        index
            .segments(Cut {
                start: 0,
                end,
                keep: Keep::Every
            })
            .is_none()
    );
    assert_eq!(
        index.segments(Cut {
            start: 1,
            end: end - 1,
            keep: Keep::EveryAnd
        }),
        Some(std::iter::once(0..end).collect())
    );
}
