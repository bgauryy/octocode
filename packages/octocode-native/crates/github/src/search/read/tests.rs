use super::*;

/// Every caller page inside the cap lies whole inside the provider pages it
/// reads, which are of the search's one size and no more than it needs.
#[test]
fn a_caller_page_reads_the_fixed_provider_pages_that_hold_it() {
    for size in [SEARCH_PAGE, CODE_SEARCH_PAGE] {
        for per_page in [1, 3, 7, 30, 50, 99, 100] {
            for page in 1..=SEARCH_RESULT_CAP / per_page {
                let (first, last) = provider_pages(page, per_page, size).expect("inside the cap");
                let asked = (page - 1) * per_page..page * per_page;
                assert!((first - 1) * size <= asked.start && asked.end <= last * size);
                assert!(asked.start < first * size, "page {page}: no page before");
                assert!((last - 1) * size < asked.end, "page {page}: no page after");
                assert!(last * size <= SEARCH_RESULT_CAP);
            }
        }
    }
}

/// A caller page inside the cap reads the whole provider pages that hold
/// it; one that runs past the cap reads GitHub's own page.
#[test]
fn a_page_past_the_cap_is_read_as_asked() {
    assert_eq!(provider_pages(1, 100, 100), Some((1, 1)));
    assert_eq!(provider_pages(10, 100, 100), Some((10, 10)));
    assert_eq!(provider_pages(111, 9, 100), Some((10, 10)));
    assert_eq!(provider_pages(33, 30, 100), Some((10, 10)));
    assert_eq!(provider_pages(33, 30, 50), Some((20, 20)));
    assert_eq!(provider_pages(34, 30, 50), None);
    assert_eq!(provider_pages(112, 9, 100), None);
    assert_eq!(provider_pages(11, 100, 100), None);
}

/// Code search asks GitHub's largest page; the other searches no more.
#[test]
fn code_search_reads_the_largest_page() {
    assert_eq!(
        provider_page(GitHubResource::CodeSearch),
        crate::MAX_PER_PAGE
    );
    assert!(provider_page(GitHubResource::Search) <= crate::MAX_PER_PAGE);
}
