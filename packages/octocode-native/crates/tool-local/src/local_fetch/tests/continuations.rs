//! A continuation page replays the view its cursor's first page built: a
//! walk decodes, redacts and outlines its source once, never per page, and
//! a changed source ends the walk as a stale snapshot.
use super::*;
use octocode_test_support::json_fixture;

/// The test scan, counting the whole-source passes a read makes: the
/// private-key block pass and every scan of at least `whole` bytes (the
/// source-wide line redaction; a page scan is far smaller).
pub(super) struct Counting {
    whole: usize,
    scans: AtomicUsize,
    key_passes: AtomicUsize,
}

impl Counting {
    pub(super) fn of(source: &str) -> Self {
        // A page scan covers the page and its margins (8 KiB each side):
        // far less than half of these sources.
        assert!(source.len() >= 96 * 1024, "{} bytes", source.len());
        Self {
            // The key-block pass may shorten the source it hands on.
            whole: source.len() / 2,
            scans: AtomicUsize::new(0),
            key_passes: AtomicUsize::new(0),
        }
    }

    pub(super) fn passes(&self) -> (usize, usize) {
        (
            self.key_passes.load(Ordering::SeqCst),
            self.scans.load(Ordering::SeqCst),
        )
    }
}

impl ContentScan for Counting {
    fn sanitize(
        &self,
        text: &str,
        path: &Path,
    ) -> Result<(String, Vec<String>), (ErrorCode, String)> {
        if text.len() >= self.whole {
            self.scans.fetch_add(1, Ordering::SeqCst);
        }
        Safe.sanitize(text, path)
    }

    fn redact_key_blocks<'a>(&self, content: &'a str) -> (std::borrow::Cow<'a, str>, bool) {
        self.key_passes.fetch_add(1, Ordering::SeqCst);
        octocode_runtime_base::security::redact_private_key_blocks(content)
    }
}

/// Every page of `query` at `window`, following each next page.
fn walk(
    query: &LocalFetchQuery,
    paths: &Paths,
    scan: &impl ContentScan,
    window: usize,
) -> Vec<LocalFetchResult> {
    let mut pages = Vec::new();
    let mut query = query.clone();
    loop {
        let page = execute_local_fetch(&query, paths, scan, &NeverCancel, Some(window), false);
        assert_eq!(page.error_code, None, "{page:?}");
        let next = page
            .next
            .as_ref()
            .and_then(|next| next.continue_window.clone());
        pages.push(page);
        assert!(pages.len() < 500, "walk does not end");
        let Some(next) = next else {
            return pages;
        };
        query = next.query;
    }
}

/// `text` without the separator lines between windows: a page never starts
/// or ends on one, so a walk's pages hold the rows of the one-page read.
fn rows_only(text: &str) -> String {
    text.split_inclusive('\n')
        .filter(|line| !octocode_runtime_base::response::numbered::is_separator(line))
        .collect()
}

fn joined(pages: &[LocalFetchResult]) -> String {
    pages
        .iter()
        .map(|page| page.content.as_deref().expect("content"))
        .collect()
}

/// The whole view in one page: the walk must reconstruct it exactly.
fn one_page(query: &LocalFetchQuery, paths: &Paths) -> LocalFetchResult {
    let page = execute_local_fetch(query, paths, &Safe, &NeverCancel, Some(50_000_000), false);
    assert_eq!(page.error_code, None, "{page:?}");
    assert!(
        page.next
            .as_ref()
            .and_then(|next| next.continue_window.as_ref())
            .is_none()
    );
    page
}

/// `file` as its cursor names it: relative to the workspace root.
fn named(file: &Path) -> &Path {
    Path::new(file.file_name().expect("file name"))
}

fn rust_source(tag: &str, functions: usize) -> String {
    (0..functions)
        .map(|n| {
            format!(
                "/// {tag} {n}\npub fn {tag}_{n}(value: usize) -> usize {{\n    value + {n}\n}}\n\n"
            )
        })
        .collect()
}

#[test]
fn a_symbols_walk_outlines_its_source_once() {
    let fixture = Fixture::new();
    let source = rust_source("outlined_once", 1_500);
    let file = fixture.write("outlined_once.rs", &source);
    let paths = Paths(fixture.0.clone());
    let query = qj(named(&file), json_fixture(r#"{"view": "symbols"}"#));
    let scan = Counting::of(&source);
    let pages = walk(&query, &paths, &scan, 2_000);
    assert!(pages.len() > 2, "{} pages", pages.len());
    assert_eq!(
        scan.passes(),
        (1, 1),
        "key-block passes, whole-source scans"
    );
    assert_eq!(
        joined(&pages),
        one_page(&query, &paths).content.expect("outline")
    );
}

/// A walk started with an absolute path names its file as its cursor does
/// from the first page, so the continuation is the same read.
#[test]
fn a_symbols_walk_started_by_an_absolute_path_outlines_its_source_once() {
    let fixture = Fixture::new();
    let source = rust_source("absolute_once", 1_500);
    let file = fixture.write("absolute_once.rs", &source);
    assert!(file.is_absolute(), "{file:?}");
    let paths = Paths(fixture.0.clone());
    let query = qj(&file, json_fixture(r#"{"view": "symbols"}"#));
    let scan = Counting::of(&source);
    let pages = walk(&query, &paths, &scan, 2_000);
    assert!(pages.len() > 2, "{} pages", pages.len());
    assert_eq!(
        scan.passes(),
        (1, 1),
        "key-block passes, whole-source scans"
    );
    assert_eq!(
        joined(&pages),
        one_page(&query, &paths).content.expect("outline")
    );
}

#[test]
fn a_match_walk_scans_its_source_once() {
    let fixture = Fixture::new();
    let source: String = (1..=10_000)
        .map(|n| {
            format!(
                "line {n} {}\n",
                if n % 7 == 0 {
                    "scanned_once_hit"
                } else {
                    "plain"
                }
            )
        })
        .collect();
    let file = fixture.write("scanned_once.txt", &source);
    let paths = Paths(fixture.0.clone());
    let query = qj(
        named(&file),
        json_fixture(r#"{"matchString": ["scanned_once_hit"]}"#),
    );
    let scan = Counting::of(&source);
    let pages = walk(&query, &paths, &scan, 1_500);
    assert!(pages.len() > 2, "{} pages", pages.len());
    assert_eq!(
        scan.passes(),
        (1, 1),
        "key-block passes, whole-source scans"
    );
    assert_eq!(
        rows_only(&joined(&pages)),
        rows_only(&one_page(&query, &paths).content.expect("matches"))
    );
    let matched: Vec<usize> = pages
        .iter()
        .flat_map(|page| page.matched_lines.clone())
        .collect();
    assert_eq!(matched, (7..=10_000).step_by(7).collect::<Vec<_>>());
}

/// A warning about the whole read (a range past the file end) is stated
/// once, on the read's first page: a later page repeats no read-wide fact.
#[test]
fn a_read_wide_warning_is_stated_on_the_first_page_only() {
    let fixture = Fixture::new();
    let source: String = (1..=2_000)
        .map(|n| format!("line {n} {}\n", "x".repeat(50)))
        .collect();
    let file = fixture.write("long.txt", &source);
    let file = named(&file);
    let paths = Paths(fixture.0.clone());
    let query = qj(
        file,
        serde_json::json!({"ranges":[{"startLine":1,"endLine":2_000},{"startLine":5_000}]}),
    );
    let scan = Counting::of(&source);
    let pages = walk(&query, &paths, &scan, 1_500);
    assert!(pages.len() > 2, "{} pages", pages.len());
    let past_end = |page: &LocalFetchResult| {
        page.warnings
            .iter()
            .any(|warning| warning.contains("starts past the file end"))
    };
    assert!(past_end(&pages[0]), "{:?}", pages[0].warnings);
    for (at, page) in pages.iter().enumerate().skip(1) {
        assert!(!past_end(page), "page {}: {:?}", at + 1, page.warnings);
    }
}

/// The key-block pass runs over the whole source before any window is cut,
/// so a block that spans page windows is redacted on every page a
/// continuation replays.
#[test]
fn a_key_block_across_page_windows_stays_redacted_on_every_page() {
    let fixture = Fixture::new();
    let body =
        |n: usize| format!("MIIEpQIBAAKCAQEAspanningKeyBody{n:04}AAAAAAAAAAAAAAAAAAAAAAAAAAAA");
    let mut source: String = (1..=3_000)
        .map(|n| format!("before spanning {n}\n"))
        .collect();
    source.push_str("-----BEGIN RSA PRIVATE KEY-----\n");
    for n in 0..120 {
        source.push_str(&body(n));
        source.push('\n');
    }
    source.push_str("-----END RSA PRIVATE KEY-----\n");
    source.extend((1..=3_000).map(|n| format!("after spanning {n}\n")));
    let file = fixture.write("spanning.txt", &source);
    let file = named(&file);
    let paths = Paths(fixture.0.clone());
    let total = source.lines().count();
    let query = qj(
        file,
        serde_json::json!({"ranges":[{"startLine":1,"endLine":total}]}),
    );
    let scan = Counting::of(&source);
    let pages = walk(&query, &paths, &scan, 1_500);
    let key_pages = pages
        .iter()
        .filter(|page| {
            page.content.as_deref().is_some_and(|text| {
                text.contains(&octocode_runtime_base::security::key_fragment_placeholder())
            })
        })
        .count();
    assert!(key_pages > 1, "the block spans {key_pages} pages");
    for page in &pages {
        let text = page.content.as_deref().expect("content");
        assert!(!text.contains("spanningKeyBody"), "key body leaked: {text}");
    }
    assert_eq!(
        scan.passes(),
        (1, 1),
        "key-block passes, whole-source scans"
    );
    assert_eq!(
        joined(&pages),
        one_page(&query, &paths).content.expect("range")
    );
}

/// Only a page that issues a next page keeps its view: a one-page read
/// keeps nothing. A whole-file content walk keeps its view too, though that
/// view is the unscanned source: every page cut from a kept view is scanned
/// as a first page is, and the page scan is what protects the output
/// (`whole_walks` proves each replayed page equals its cold read).
#[test]
fn only_a_continued_view_is_kept() {
    let fixture = Fixture::new();
    let paths = Paths(fixture.0.clone());
    let kept = |name: &str, source: &str, fields: serde_json::Value| {
        let file = fixture.write(name, source);
        let page = execute_local_fetch(
            &qj(&file, fields),
            &paths,
            &Safe,
            &NeverCancel,
            Some(2_000),
            false,
        );
        assert_eq!(page.error_code, None, "{page:?}");
        let continues = page
            .next
            .as_ref()
            .is_some_and(|next| next.continue_window.is_some());
        let sha = page.source_sha256.expect("digest");
        (
            continues,
            octocode_tools_shared::source_view::retained::holds(&sha),
        )
    };
    let symbols = json_fixture(r#"{"view": "symbols"}"#);
    assert_eq!(
        kept("kept_one.rs", &rust_source("kept_one", 2), symbols.clone()),
        (false, false)
    );
    assert_eq!(
        kept("kept_many.rs", &rust_source("kept_many", 200), symbols),
        (true, true)
    );
    let whole: String = (1..=2_000).map(|n| format!("kept whole {n}\n")).collect();
    assert_eq!(
        kept("kept_whole.txt", &whole, serde_json::json!({})),
        (true, true)
    );
}

/// A source written after its walk began ends the walk as a stale snapshot
/// whatever its first page retained, for an outline and a match read.
#[test]
fn a_changed_source_ends_a_retained_walk_as_stale() {
    let fixture = Fixture::new();
    let source = rust_source("stale_walk", 200);
    let file = fixture.write("stale_walk.rs", &source);
    let paths = Paths(fixture.0.clone());
    for fields in [
        json_fixture(r#"{"view": "symbols"}"#),
        json_fixture(r#"{"matchString": ["pub fn"]}"#),
    ] {
        fs::write(&file, &source).expect("source");
        let first = execute_local_fetch(
            &qj(&file, fields),
            &paths,
            &Safe,
            &NeverCancel,
            Some(2_000),
            false,
        );
        let next = first
            .next
            .and_then(|next| next.continue_window)
            .expect("next page");
        fs::write(&file, source.replace("value + 1", "value + 2")).expect("edit");
        let page =
            execute_local_fetch(&next.query, &paths, &Safe, &NeverCancel, Some(2_000), false);
        assert_eq!(page.error_code, Some(ErrorCode::StaleSnapshot), "{page:?}");
        assert_eq!(page.content, None);
    }
}
