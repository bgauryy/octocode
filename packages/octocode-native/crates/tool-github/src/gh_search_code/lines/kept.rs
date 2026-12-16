//! Scans kept by what they read: a repeated search whose files a saved answer
//! served lists them as scanned before ([`SCANNED`]).
#[cfg(test)]
use super::Window;
use super::{FileHits, Listing, SharedHits, scan_terms};
use octocode_runtime_base::security::scan::ContentScan;

/// Blobs as scanned, by everything the scan reads: the bytes (by digest),
/// the path, the keywords, the goal and the window, under the scanner's
/// limits. A repeated search whose files a saved answer served lists them
/// as scanned before, not sealed and outlined again. Only the process's own
/// scanner's work is kept.
static SCANNED: octocode_tools_shared::page_memo::PageMemo<SharedHits> =
    octocode_tools_shared::page_memo::PageMemo::reusable();

/// Where [`SCANNED`] keeps a scan: its key and the scanner limits it was
/// made under. `None` when the scan is not the process scanner's own work,
/// which is never kept.
#[derive(Clone)]
pub(super) struct KeptKey {
    key: String,
    policy: String,
}

impl KeptKey {
    pub(super) fn of(
        bytes: &[u8],
        path: &str,
        listing: &Listing<'_>,
        security: &impl ContentScan,
    ) -> Option<Self> {
        let scanner = security.kept()?;
        let Listing {
            terms,
            goal,
            window,
            ..
        } = *listing;
        Some(Self {
            key: format!(
                "{}\n{path}\n{:?}\n{:?}\n{goal}\n{}:{}",
                octocode_engine::digest::sha256(bytes),
                terms.all,
                terms.any,
                window.before,
                window.after,
            ),
            policy: format!("{:?}", scanner.limits()),
        })
    }

    /// The kept scan, when the same blob was scanned the same way.
    pub(super) fn kept(&self) -> Option<SharedHits> {
        SCANNED.get(&self.key, &self.policy, SharedHits::clone)
    }
}

/// [`scan`], answered from [`SCANNED`] when the same blob was scanned the
/// same way, and kept there after.
#[cfg(test)]
pub(super) fn scan_kept(
    bytes: &[u8],
    path: &str,
    keywords: &[String],
    goal: &str,
    window: Window,
    security: &impl ContentScan,
) -> SharedHits {
    let listing = Listing::new(keywords, &[], goal, window);
    let key = KeptKey::of(bytes, path, &listing, security);
    if let Some(hits) = key.as_ref().and_then(KeptKey::kept) {
        return hits;
    }
    scan_keeping(bytes, path, &listing, security, key)
}

/// [`scan_terms`], kept under `key` ([`KeptKey::of`]) when it has one.
pub(super) fn scan_keeping(
    bytes: &[u8],
    path: &str,
    listing: &Listing<'_>,
    security: &impl ContentScan,
    key: Option<KeptKey>,
) -> SharedHits {
    let hits = SharedHits::new(scan_terms(bytes, path, listing, security));
    let Some(KeptKey { key, policy }) = key else {
        return hits;
    };
    // A scan a deadline stopped (its outline cut short) is never kept.
    if octocode_engine::deep_stack::current_stop()
        .is_some_and(|stop| stop.load(std::sync::atomic::Ordering::Relaxed))
    {
        return hits;
    }
    SCANNED.put(key, policy, retained_bytes(&hits), SharedHits::clone(&hits));
    hits
}

/// The cached scan owns the buffers as well as their text. In particular a
/// file with many short hits spends more on line headers than on the text.
pub(super) fn retained_bytes(hits: &FileHits) -> usize {
    let base = std::mem::size_of::<FileHits>() + 2 * std::mem::size_of::<usize>();
    let FileHits::Lines {
        lines,
        matched,
        subsets,
        declared,
        ..
    } = hits
    else {
        return base;
    };
    base + lines.capacity() * std::mem::size_of::<String>()
        + lines.iter().map(String::capacity).sum::<usize>()
        + matched.capacity() * std::mem::size_of::<u32>()
        + std::mem::size_of_val(subsets.as_ref())
        + subsets.partial.capacity() * std::mem::size_of::<u32>()
        + subsets.windowed.capacity() * std::mem::size_of::<super::Windowed>()
        + declared.capacity() * std::mem::size_of::<super::Declared>()
        + declared
            .iter()
            .map(|declared| declared.kind.capacity() + declared.name.capacity())
            .sum::<usize>()
}
