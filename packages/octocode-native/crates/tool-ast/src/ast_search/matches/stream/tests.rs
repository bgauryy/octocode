use super::*;
use octocode_test_support::json_fixture;

fn group(header: usize, sizes: &[usize]) -> Group {
    Group {
        row: json_fixture(r#"{"path": "f"}"#),
        source_descriptors: Vec::new(),
        chars: header,
        sizes: sizes.to_vec(),
        held: None,
        nested: Default::default(),
        priced: None,
    }
}

/// Files built without rows: their rows cost their prices, naming nothing.
fn unnamed(count: usize) -> Vec<Built> {
    (0..count)
        .map(|_| Built {
            rows: Err(Vec::new()),
            view: Default::default(),
        })
        .collect()
}

/// One walked page: its rows as `(file, index)`, what it spent, and
/// whether it outgrew the budget.
type Walked = (Vec<(usize, usize)>, usize, bool);

/// Walk `groups` page by page from row 0.
fn walk(groups: &[Group], limit: usize, (budget, census): (usize, usize)) -> Vec<Walked> {
    let mut pages = Vec::new();
    let mut local = 0;
    let spans = Bounds::default().spans(groups);
    while let Some(start) = locate(&spans, local) {
        let census = if local == 0 { census } else { 0 };
        let reach = reach(groups, &spans, start, limit, (budget, census));
        let built = unnamed(reach.len());
        let (slices, oversized) = cut_content(
            &groups[reach.clone()],
            &spans[reach.clone()],
            &built,
            start.1,
            limit,
            (budget, census),
        );
        let mut rows = Vec::new();
        let mut used = census;
        for (at, slice) in slices.iter().enumerate() {
            let file = reach.start + at;
            used += groups[file].chars + groups[file].sizes[slice.clone()].iter().sum::<usize>();
            rows.extend(slice.clone().map(|index| (file, index)));
        }
        assert!(!rows.is_empty(), "a page always moves");
        local += rows.len();
        pages.push((rows, used, oversized));
        assert!(pages.len() < 100, "nonterminating walk");
    }
    pages
}

/// Every row lands on exactly one page, in walk order; a page holds at most
/// `limit` rows within the budget, a file's header charged once per page;
/// and no page but the last is short by more than the row after it.
#[test]
fn every_row_lands_on_one_page_within_limit_and_budget() {
    let groups = [group(10, &[5, 5, 5]), group(10, &[5]), group(10, &[5, 5])];
    for (limit, budget) in [(1, 1000), (2, 1000), (4, 1000), (usize::MAX, 30), (3, 25)] {
        let pages = walk(&groups, limit, (budget, 0));
        let seen = pages
            .iter()
            .flat_map(|(rows, ..)| rows.clone())
            .collect::<Vec<_>>();
        let all = [(0, 0), (0, 1), (0, 2), (1, 0), (2, 0), (2, 1)];
        assert_eq!(seen, all, "{limit} {budget}");
        for (at, (rows, used, oversized)) in pages.iter().enumerate() {
            assert!(!oversized && *used <= budget, "{limit} {budget}: {used}");
            assert!(rows.len() <= limit, "{limit} {budget}");
            if let Some((next, ..)) = pages.get(at + 1)
                && rows.len() < limit
            {
                let (file, index) = next[0];
                let header = if file == rows.last().expect("a row").0 {
                    0
                } else {
                    groups[file].chars
                };
                assert!(
                    used + header + groups[file].sizes[index] > budget,
                    "{limit} {budget}: page {at} short"
                );
            }
        }
    }
    assert_eq!(walk(&groups, 4, (1000, 0)).len(), 2);
}

/// A row larger than the budget still takes a page alone, and the cut says
/// a page outgrew it.
#[test]
fn a_row_over_the_budget_takes_a_page_alone_and_is_flagged() {
    let groups = [group(10, &[5, 500, 5])];
    let pages = walk(&groups, usize::MAX, (100, 0));
    let rows = pages
        .iter()
        .map(|(rows, ..)| rows.clone())
        .collect::<Vec<_>>();
    assert_eq!(rows, [vec![(0, 0)], vec![(0, 1)], vec![(0, 2)]]);
    assert_eq!(
        pages
            .iter()
            .map(|(.., oversized)| *oversized)
            .collect::<Vec<_>>(),
        [false, true, false]
    );
}

/// Page 1 carries the scan's census besides its rows: it is charged to the
/// first page, which with it spends no more than the budget, and every row
/// still lands on exactly one page.
#[test]
fn page_one_is_charged_its_census_and_every_row_lands_once() {
    let groups = [group(10, &[5; 6]), group(10, &[5; 6])];
    let budget = 40;
    for census in [0, 5, 12, budget - 15] {
        let pages = walk(&groups, usize::MAX, (budget, census));
        for (rows, used, oversized) in &pages {
            assert!(
                !oversized && *used <= budget,
                "census {census}: {rows:?} {used}"
            );
        }
        assert_eq!(pages.iter().map(|(rows, ..)| rows.len()).sum::<usize>(), 12);
    }
    // A census that leaves page 1 no room for its first row still moves the
    // walk: that row takes page 1 alone, flagged over the budget.
    let pages = walk(&groups, usize::MAX, (budget, budget));
    assert_eq!(pages[0].0, [(0, 0)]);
    assert!(pages[0].2);
}

/// The pagination of a content page states the walk's offset, length and
/// total; one past the last is out of range.
#[test]
fn a_content_page_states_its_place_in_the_walk() {
    let page = content_pagination(10, 5, 20);
    assert_eq!(
        (&page["offset"], &page["length"], &page["total"]),
        (&json_fixture("10"), &json_fixture("5"), &json_fixture("20"))
    );
    assert_eq!(page["hasMore"], true);
    assert_eq!(content_pagination(15, 5, 20)["hasMore"], false);
    assert_eq!(content_pagination(20, 0, 20)["outOfRange"], true);
}

/// A window's stream starts past the matches of its first file the window
/// before listed and ends at the page start inside its last file: walking
/// its pages lists exactly the matches between, each once.
#[test]
fn a_bounded_stream_pages_only_its_own_matches() {
    let groups = [group(10, &[5; 5]), group(10, &[5; 3])];
    let bounds = Bounds {
        carry: 2,
        split: Some(1),
    };
    let spans = bounds.spans(&groups);
    assert_eq!(spans, [2..5, 0..1]);
    assert_eq!(bounds.total(&groups), 4);
    let mut seen = Vec::new();
    let mut local = 0;
    while let Some(start) = locate(&spans, local) {
        let reach = reach(&groups, &spans, start, 2, (1000, 0));
        let built = unnamed(reach.len());
        let (slices, _) = cut_content(
            &groups[reach.clone()],
            &spans[reach.clone()],
            &built,
            start.1,
            2,
            (1000, 0),
        );
        for (at, slice) in slices.iter().enumerate() {
            seen.extend(slice.clone().map(|index| (reach.start + at, index)));
        }
        local += slices.iter().map(ExactSizeIterator::len).sum::<usize>();
    }
    assert_eq!(seen, [(0, 2), (0, 3), (0, 4), (1, 0)]);
}

/// A file view's page is priced as it publishes ([`ListedCost`]): grouped by
/// folder where that is shorter, so a page holds every file its grouped
/// form fits, and a rank that returns to a folder opens it again.
#[test]
fn a_file_page_holds_what_its_published_form_fits() {
    use octocode_runtime_base::response::groups::{Order, folder_header_chars};
    let dir = "a/very/long/folder/name";
    let entries = (0..10)
        .map(|_| ListedFile {
            flat: 60,
            dir: dir.to_owned(),
            named: 10,
        })
        .collect::<Vec<_>>();
    let grouped = folder_header_chars(dir) - 1 + 10 * 10;
    assert!(
        grouped < 200 && 10 * 60 > 200,
        "the fixture tells the forms apart"
    );
    assert_eq!(
        fill_listed(&entries, 0, (usize::MAX, 200, 0), Order::Merged),
        0..10
    );
    // A census beside page 1 counts too; `limit` still caps it.
    assert_eq!(
        fill_listed(&entries, 0, (usize::MAX, grouped, 1), Order::Merged).len(),
        9
    );
    assert_eq!(fill_listed(&entries, 0, (3, 200, 0), Order::Merged), 0..3);
    // Alternating folders: merged groups pay each header once, runs pay one
    // per switch, so runs fit fewer.
    let mixed = (0..10)
        .map(|index| ListedFile {
            flat: 60,
            dir: format!("{dir}{}", index % 2),
            named: 10,
        })
        .collect::<Vec<_>>();
    let merged = fill_listed(&mixed, 0, (usize::MAX, 200, 0), Order::Merged).len();
    let runs = fill_listed(&mixed, 0, (usize::MAX, 200, 0), Order::Runs).len();
    assert!(runs < merged, "runs {runs} merged {merged}");
    // A page never holds less than one file.
    assert_eq!(
        fill_listed(&entries, 4, (usize::MAX, 1, 0), Order::Merged),
        4..5
    );
}
