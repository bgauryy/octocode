//! A read's line page is counted in the unit the response page is: each
//! line as the response publishes it (`response::numbered`: its own
//! number's gutter, a window separator as one `--` line), so a row whose
//! published size fits its share arrives whole, in one page.
use super::*;
use octocode_runtime_base::response::read_share::published_chars;

/// Response chars of `row` once published.
fn published(row: &LocalFetchResult) -> usize {
    published_chars(&serde_json::to_value(row).expect("row")).row
}

/// `lines` lines, every `every`-th of which holds `hit`: a match read of it
/// returns one window per hit, a separator between each two.
fn spaced_hits(lines: usize, every: usize) -> String {
    (1..=lines)
        .map(|n| {
            if n % every == 0 {
                format!("export const hit_{n} = compute({n});\n")
            } else {
                format!("const filler_{n} = {n};\n")
            }
        })
        .collect()
}

/// The read of `source` as `q` asks with a window wide enough for all of it.
fn whole(source: &str, q: &LocalFetchQuery) -> LocalFetchResult {
    let row = fetch_window(source, q, source.len() * 16);
    assert!(row.next.is_none(), "one page: {row:?}");
    row
}

/// Every read whose published row is at most its window arrives in one
/// page: a match read whose separators publish as `--` lines and whose
/// gutters are its own line numbers, and a whole read of a file whose early
/// lines have short gutters, each read at exactly its published size.
#[test]
fn a_read_whose_published_row_fits_its_window_arrives_in_one_page() {
    let reads = [
        (
            spaced_hits(1_200, 9),
            query(json!({"matchString": ["hit_"]})),
        ),
        (filler(150), query(json!({}))),
    ];
    for (source, q) in &reads {
        let whole = whole(source, q);
        let size = published(&whole);
        let fitted = fetch_window(source, q, size);
        assert!(
            fitted.next.is_none(),
            "a {size}-char row cut at a {size}-char window: {:?}",
            fitted.pagination
        );
        assert_eq!(fitted.content, whole.content);
        assert_eq!(published(&fitted), size);
    }
}

/// Every page a window cuts publishes within the window (a page of one line
/// is indivisible and may not, nor may a first page whose lead, every hit of
/// the read, crowds the window: its lines keep half of it, as every page
/// budget's floor does, and the response pager splits the row), and the
/// pages of a walk show every source line once.
#[test]
fn every_line_page_publishes_within_its_window() {
    let source = spaced_hits(600, 7);
    let q = query(json!({"matchString": ["hit_"]}));
    let whole = whole(&source, &q);
    let size = published(&whole);
    let every: Vec<usize> = whole
        .source_line_ranges
        .iter()
        .flat_map(|range| range.start..=range.end)
        .collect();
    for window in (size / 8..=size).step_by(size / 16) {
        let mut q = q.clone();
        let mut shown = Vec::new();
        for _ in 0..source.len() {
            let page = fetch_window(&source, &q, window);
            let lines = page.returned_lines.unwrap_or(0);
            let row = published_chars(&serde_json::to_value(&page).expect("row"));
            // Its lead (every hit) rides ahead of its lines once published.
            let lines_text = {
                let mut bare = serde_json::to_value(&page).expect("row");
                bare.as_object_mut()
                    .expect("row")
                    .shift_remove(octocode_runtime_base::response::numbered::OUTLINE);
                published_chars(&bare).text
            };
            let crowded = page.outline.is_some() && row.row - lines_text > window / 2;
            assert!(
                row.row <= window || lines <= 1 || crowded,
                "{window}: {} chars for {lines} lines",
                row.row
            );
            shown.extend(
                page.source_line_ranges
                    .iter()
                    .flat_map(|range| range.start..=range.end),
            );
            let Some(next) = page.next.and_then(|next| next.continue_window) else {
                break;
            };
            q = next.query;
        }
        assert_eq!(shown, every, "{window}: every selected line once, in order");
    }
}
