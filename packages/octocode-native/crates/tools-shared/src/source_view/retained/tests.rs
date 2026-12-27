use super::*;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::security::ContentSecurity;
use std::path::Path;

/// A raw selection needs its source-line index to place byte windows.
/// Keeping the index lets every continuation reuse the first scan's
/// allocation instead of building a source-sized table for each page.
#[test]
fn selection_pages_reuse_the_scanned_source_line_index() {
    let source = (0..512)
        .map(|line| format!("let retained_line_{line} = {line};\n"))
        .collect::<String>();
    let path = Path::new("/fixture/retained_source_index.rs");
    let q: LocalFetchQuery = serde_json::from_value(serde_json::json!({
        "path": path,
        "ranges": [{"startLine": 100, "endLine": 400}],
        "limit": 2,
    }))
    .expect("read query");
    let facts = SourceFacts::default();
    let security = ContentSecurity::new();
    let first = super::super::view::process_fetched_content(
        &q,
        source.as_bytes(),
        path,
        &facts,
        &security,
        &NeverCancel,
    );
    assert!(first.error.is_none(), "{first:?}");
    let next = first
        .next
        .and_then(|next| next.continue_window)
        .expect("selection spans several pages");
    let sha256 = octocode_engine::digest::sha256(source.as_bytes());
    let paths = (path, "retained_source_index.rs");
    let scanned = ScannedSource::of(None, &q, &sha256, paths, &facts, &security)
        .expect("range scan")
        .read(&q, &|| false)
        .0
        .expect("scan retained");
    let kept = Retention::of(&q, &sha256, paths, &facts, &security)
        .expect("view retention")
        .replay(&next.query)
        .expect("view retained");
    assert!(Arc::ptr_eq(
        scanned.offsets.as_ref().expect("scanned source index"),
        kept.source.offsets.as_ref().expect("retained source index"),
    ));
    forget_view(&sha256);
    forget_scan(&sha256);
}

#[test]
fn compact_view_retains_scanned_source_for_followup_range_and_content_reads() {
    use octocode_runtime_base::security::scan::ContentScan;
    use std::borrow::Cow;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingScan {
        inner: ContentSecurity,
        scans: AtomicUsize,
    }
    impl ContentScan for CountingScan {
        fn sanitize(
            &self,
            text: &str,
            path: &Path,
        ) -> Result<(String, Vec<String>), (octocode_contract_types::ErrorCode, String)> {
            self.inner.sanitize(text, path)
        }
        fn redact_key_blocks<'a>(&self, content: &'a str) -> (Cow<'a, str>, bool) {
            self.scans.fetch_add(1, Ordering::Relaxed);
            self.inner.redact_key_blocks(content)
        }
    }

    let source = (0..120)
        .map(|line| format!("pub fn symbol_fn_{line}() -> usize {{ {line} }}\n"))
        .collect::<String>();
    let path = Path::new("/fixture/compact_then_ranges.rs");
    let sha256 = octocode_engine::digest::sha256(source.as_bytes());
    forget_scan(&sha256);

    let facts = SourceFacts::default();
    let security = CountingScan {
        inner: ContentSecurity::new(),
        scans: AtomicUsize::new(0),
    };

    let compact_q: LocalFetchQuery = serde_json::from_value(serde_json::json!({
        "path": path,
        "view": "compact",
    }))
    .expect("compact query");
    let first = super::super::view::process_fetched_content(
        &compact_q,
        source.as_bytes(),
        path,
        &facts,
        &security,
        &NeverCancel,
    );
    assert!(first.error.is_none(), "{first:?}");
    assert_eq!(security.scans.load(Ordering::Relaxed), 1);

    let range_q1: LocalFetchQuery = serde_json::from_value(serde_json::json!({
        "path": path,
        "ranges": [{"startLine": 10, "endLine": 25}],
    }))
    .expect("first range query");
    let second = super::super::view::process_fetched_content(
        &range_q1,
        source.as_bytes(),
        path,
        &facts,
        &security,
        &NeverCancel,
    );
    assert!(second.error.is_none(), "{second:?}");
    assert_eq!(
        security.scans.load(Ordering::Relaxed),
        1,
        "follow-up range read must reuse the scanned source from compact view"
    );

    let content_q: LocalFetchQuery = serde_json::from_value(serde_json::json!({
        "path": path,
        "view": "content",
    }))
    .expect("content query");
    let third = super::super::view::process_fetched_content(
        &content_q,
        source.as_bytes(),
        path,
        &facts,
        &security,
        &NeverCancel,
    );
    assert!(third.error.is_none(), "{third:?}");
    assert_eq!(
        security.scans.load(Ordering::Relaxed),
        1,
        "follow-up content read must also reuse the already-retained scanned source"
    );

    forget_view(&sha256);
    forget_scan(&sha256);
}
