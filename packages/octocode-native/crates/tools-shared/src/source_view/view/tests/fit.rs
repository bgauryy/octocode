//! Pages cut to fit the row's share of a small response window.
use super::*;
use octocode_contract_types::LocalFetchQuery;
use octocode_test_support::json_fixture;

/// A file of short lines read under a window too small for the whole file
/// is cut to whole-line pages: each page states the unit its
/// `nextPage` pages in, no page calls the file one long line, and the
/// walk reaches every byte exactly once.
#[test]
fn a_page_cut_to_a_small_window_states_the_unit_it_pages_in() {
    let math = "export const add = (a: number, b: number) => a + b;\nexport const sub = (a: number, b: number) => a - b;\n";
    let lines = (1..=41)
        .map(|n| format!("export const value{n} = {n};\n"))
        .collect::<String>();
    for source in [math, &lines] {
        for window in (40..=600).step_by(8) {
            let facts = SourceFacts {
                window: Some(window),
                ..SourceFacts::default()
            };
            let mut query: LocalFetchQuery =
                serde_json::from_value(json_fixture(r#"{"path": "/fixture/math.ts"}"#))
                    .expect("canonical read");
            let mut walked = String::new();
            for _ in 0..=source.len() {
                let page = process_fetched_content(
                    &query,
                    source.as_bytes(),
                    Path::new("/fixture/math.ts"),
                    &facts,
                    &ContentSecurity::new(),
                    &NeverCancel,
                );
                assert_eq!(page.status, ReadStatus::Success, "{window}: {page:?}");
                assert!(
                    !page
                        .warnings
                        .iter()
                        .any(|w| w.starts_with("One line fills")),
                    "{window}: {:?}",
                    page.warnings
                );
                walked.push_str(page.content.as_deref().unwrap_or_default());
                let pagination = page.pagination.expect("pagination");
                let Some(next) = page.next.and_then(|next| next.continue_window) else {
                    break;
                };
                assert_eq!(
                    pagination.unit,
                    local_fetch_query::unit(&next.query),
                    "{window}: {pagination:?} pages on with {:?}",
                    next.query
                );
                query = next.query;
            }
            assert_eq!(walked, source, "{window}");
        }
    }
}

/// Each hit line of a JSON document brings its key path, so a page holds as
/// many hit lines as fit with theirs: the row as published fits its share on
/// every page, and the walk shows every hit line once.
#[test]
fn a_page_of_hits_fits_its_share_with_their_key_paths() {
    const HITS: usize = 200;
    const SHARE: usize = 8_000;
    let source = format!(
        "{{\"entries\": {{\n{}\n}}}}\n",
        (0..HITS)
            .map(|n| format!("\"a/long/path/to/package-{n:03}\": {{\n\"x\": {n}\n}}"))
            .collect::<Vec<_>>()
            .join(",\n")
    );
    let path = Path::new("/fixture/lock.json");
    let facts = SourceFacts {
        window: Some(SHARE),
        ..SourceFacts::default()
    };
    let mut query: LocalFetchQuery =
        serde_json::from_value(serde_json::json!({"path": path, "matchString": ["\"x\""]}))
            .expect("a match read");
    let (mut shown, mut pages) = (Vec::new(), 0);
    loop {
        let page = process_fetched_content(
            &query,
            source.as_bytes(),
            path,
            &facts,
            &ContentSecurity::new(),
            &NeverCancel,
        );
        assert_eq!(page.status, ReadStatus::Success, "{page:?}");
        pages += 1;
        let row = serde_json::to_value(&page).expect("a row");
        let published = octocode_runtime_base::response::read_share::published_chars(&row);
        assert!(published.row <= SHARE, "page {pages}: {}", published.row);
        let hits = page
            .content
            .iter()
            .flat_map(|content| content.lines())
            .filter(|line| line.contains("\"x\""))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        assert_eq!(page.match_keys.len(), hits.len(), "page {pages}: {page:?}");
        shown.extend(hits);
        match page.next.and_then(|next| next.continue_window) {
            Some(next) => query = next.query,
            None => break,
        }
    }
    assert!(pages > 1, "{pages}");
    let all = (0..HITS).map(|n| format!("\"x\": {n}")).collect::<Vec<_>>();
    assert_eq!(shown, all);
}
