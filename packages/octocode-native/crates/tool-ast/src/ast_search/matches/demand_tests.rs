use super::super::RowPaths;
use super::scan::{parser_extension, scan_directory};
use super::types::{Scan, ScannedFile, Scope};
use super::*;
use octocode_contract_types::AstSearchQuery;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::test_support::{Fixture, simple_policy};
use octocode_syntax::structural::FileMatches;
use serde_json::{Value, json};

/// A nested Rust fixture where `$A` matches every named node.
fn nested() -> Fixture {
    let root = Fixture::new();
    for file in 0..4 {
        let body = (0..6)
            .map(|n| format!("fn f{n}() {{ let x = g(h({n}), k(m({file}))); }}\n"))
            .collect::<String>();
        root.write(&format!("src/f{file}.rs"), body);
    }
    root
}

fn typed(row: Value) -> AstSearchQuery {
    serde_json::from_value(row).expect("canonical match row")
}

fn matched(row: &AstSearchQuery) -> MatchQuery<'_> {
    match row {
        AstSearchQuery::Match0(query) => MatchQuery::Content(query),
        AstSearchQuery::MatchView(query) => MatchQuery::Summary(query),
        _ => panic!("a match row"),
    }
}

fn scan_of(q: MatchQuery<'_>, paths: &PathPolicy) -> (Scope, Scan) {
    let scope = resolve_scope(q, paths, &NeverCancel).expect("scope");
    let scan = scan_directory(q, &scope, paths, &NeverCancel, None).expect("scan");
    (scope, scan)
}

/// A file view's scan keeps only counts and a match view's only prices:
/// neither keeps match text, and both count every match.
#[test]
fn a_scan_keeps_only_what_its_view_shows() {
    let root = nested();
    let (paths, _) = simple_policy(&root.0);
    let mut totals = Vec::new();
    for view in ["files", "countMatches", "content"] {
        let query = typed(
            json!({"operation":"match","path":root.0,"rule":{"pattern":"$A"},"parser":"rust","view":view}),
        );
        let q = matched(&query);
        let (_, scan) = scan_of(q, &paths);
        for file in &scan.files {
            assert!(file.matches.held().is_empty(), "{view}: {}", file.path);
            let kept = match &file.matches {
                FileMatches::Counted(_) => "count",
                FileMatches::Priced(_) => "price",
                FileMatches::Held(_) => "held",
            };
            let expected = if view == "content" { "price" } else { "count" };
            assert_eq!(kept, expected, "{view}");
        }
        totals.push(
            scan.files
                .iter()
                .map(|file| file.matches.len())
                .sum::<usize>(),
        );
    }
    assert!(totals[0] > 100, "{totals:?}");
    assert!(totals.iter().all(|total| *total == totals[0]), "{totals:?}");
}

/// Every page of a priced scan carries the rows, sizes and page cut the same
/// scan holding every match would: the page rebuilt from the file is the page
/// the held matches cut.
#[test]
fn a_priced_scan_pages_exactly_as_a_held_scan() {
    let root = nested();
    let (paths, _) = simple_policy(&root.0);
    for budget in [600, 2_000, 100_000] {
        let row =
            json!({"operation":"match","path":root.0,"rule":{"pattern":"$A"},"parser":"rust"});
        let first = typed(row.clone());
        let q = matched(&first);
        let (scope, priced) = scan_of(q, &paths);
        let row_paths = RowPaths::new(&paths, &scope.canonical, scope.is_file);
        let held = priced
            .files
            .iter()
            .map(|file| {
                let (source, digest) = file.source.clone().expect("scanned source");
                ScannedFile {
                    path: file.path.clone(),
                    parser: file.parser.clone(),
                    matches: FileMatches::Held(
                        match octocode_syntax::structural::file_matches(
                            &source,
                            &parser_extension(&scope, &source),
                            q.pattern_text().as_deref(),
                            None,
                            &digest,
                            (
                                octocode_runtime_base::security::SourceLimits::REAL.whole_source
                                    as u64,
                                Some(&super::super::source::judge()),
                            ),
                            &|| false,
                        )
                        .expect("rebuild")
                        {
                            octocode_syntax::structural::Rebuilt::Matches(matches) => matches,
                            _ => panic!("unchanged: {}", file.path),
                        },
                    ),
                    diagnostics: file.diagnostics.clone(),
                    status: file.status.clone(),
                    recovered: file.recovered,
                    recovered_bodies: file.recovered_bodies.clone(),
                    source: None,
                }
            })
            .collect::<Vec<_>>();
        let total = priced
            .files
            .iter()
            .map(|file| file.matches.len())
            .sum::<usize>();
        let mut local = 0;
        let mut pages = 0;
        while local < total {
            let mut from_prices =
                group_files(q, &priced.files, row_paths, &NeverCancel).expect("grouped");
            let mut expected = group_files(q, &held, row_paths, &NeverCancel).expect("grouped");
            let spans = stream::Bounds::default().spans(&from_prices.groups);
            assert_eq!(spans, stream::Bounds::default().spans(&expected.groups));
            let start = stream::locate(&spans, local).expect("a row");
            let reach = stream::reach(&from_prices.groups, &spans, start, usize::MAX, (budget, 0));
            assert_eq!(
                reach,
                stream::reach(&expected.groups, &spans, start, usize::MAX, (budget, 0))
            );
            let mut shown = Vec::new();
            for (groups, files) in [
                (&mut from_prices.groups, &priced.files),
                (&mut expected.groups, &held),
            ] {
                let built = groups::build_files(
                    q,
                    &scope,
                    files,
                    &mut groups[reach.clone()],
                    row_paths,
                    None,
                    &NeverCancel,
                )
                .expect("built");
                let (slices, _) = stream::cut_content(
                    &groups[reach.clone()],
                    &spans[reach.clone()],
                    &built,
                    start.1,
                    usize::MAX,
                    (budget, 0),
                );
                for ((group, file), slice) in
                    groups[reach.clone()].iter_mut().zip(built).zip(&slices)
                {
                    let Ok(rows) = file.rows else {
                        panic!("finished rows");
                    };
                    groups::show(group, &rows, slice.clone(), file.outline.as_ref());
                }
                shown.push((
                    slices.clone(),
                    groups[reach.start..reach.start + slices.len()]
                        .iter()
                        .map(|group| (group.row.clone(), group.chars, group.sizes.clone()))
                        .collect::<Vec<_>>(),
                ));
            }
            assert_eq!(shown[0], shown[1], "budget {budget} row {local}");
            local += shown[0].0.iter().map(ExactSizeIterator::len).sum::<usize>();
            pages += 1;
            assert_eq!(from_prices.total_matches, expected.total_matches);
        }
        assert!(budget > 2_000 || pages > 1, "budget {budget} cuts pages");
    }
}

/// A priced file edited after its scan is never shown from its new bytes:
/// its page cannot be rebuilt.
#[test]
fn a_priced_file_edited_after_its_scan_rebuilds_no_page() {
    let root = nested();
    let (paths, _) = simple_policy(&root.0);
    let query =
        typed(json!({"operation":"match","path":root.0,"rule":{"pattern":"$A"},"parser":"rust"}));
    let q = matched(&query);
    let (scope, scan) = scan_of(q, &paths);
    let row_paths = RowPaths::new(&paths, &scope.canonical, scope.is_file);
    let mut grouped = group_files(q, &scan.files, row_paths, &NeverCancel).expect("grouped");
    std::fs::write(root.0.join("src/f0.rs"), "fn z() {}\n").expect("edit");
    assert!(
        groups::build_files(
            q,
            &scope,
            &scan.files,
            &mut grouped.groups,
            row_paths,
            None,
            &NeverCancel
        )
        .is_err()
    );
}

/// A shown priced file whose unchanged bytes do not finish matching on its
/// page (an execution limit; here, no grammar for them under the name they
/// are read by) is shown without rows, its diagnostics returned to say why,
/// rather than reported as changed: a fresh page over an unchanged file
/// never restarts.
#[test]
fn a_priced_file_whose_match_does_not_finish_is_shown_unevaluated() {
    let root = nested();
    let (paths, _) = simple_policy(&root.0);
    let query =
        typed(json!({"operation":"match","path":root.0,"rule":{"pattern":"$A"},"parser":"rust"}));
    let q = matched(&query);
    let (scope, mut scan) = scan_of(q, &paths);
    // Fit two complete files including their source correspondence; this test
    // exercises rebuilding an unevaluated file beside a healthy sibling.
    let budget = scan
        .files
        .iter()
        .take(2)
        .map(|file| match &file.matches {
            octocode_syntax::structural::FileMatches::Priced(prices) => {
                prices.iter().map(|price| *price as usize).sum::<usize>() + 4096
            }
            _ => panic!("fixture must use priced matching"),
        })
        .sum();
    let (source, digest) = scan.files[0].source.clone().expect("scanned source");
    let renamed = source.with_extension("unparsed");
    std::fs::copy(&source, &renamed).expect("same bytes");
    scan.files[0].source = Some((renamed, digest));
    let row_paths = RowPaths::new(&paths, &scope.canonical, scope.is_file);
    let mut grouped = group_files(q, &scan.files, row_paths, &NeverCancel).expect("grouped");
    let spans = stream::Bounds::default().spans(&grouped.groups);
    let reach = stream::reach(&grouped.groups, &spans, (0, 0), usize::MAX, (budget, 0));
    assert!(reach.len() > 1, "{reach:?}");
    let Ok(built) = groups::build_files(
        q,
        &scope,
        &scan.files,
        &mut grouped.groups[reach.clone()],
        row_paths,
        None,
        &NeverCancel,
    ) else {
        panic!("unchanged bytes are not a changed file");
    };
    let Err(diagnostics) = &built[0].rows else {
        panic!("the first file did not finish");
    };
    assert_eq!(diagnostics[0].code, "structural.language.unsupported");
    assert!(built[1..].iter().all(|file| file.rows.is_ok()));
    assert!(
        grouped.groups[reach]
            .iter()
            .all(|group| group.priced.is_none())
    );
}
