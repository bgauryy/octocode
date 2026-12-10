//! The immutable, content-addressed capture storage a URL capture saves to
//! and its read lead reads back.
use super::{Captured, Selection, SourceReader, capture_root};
use crate::judgment::ClassificationError;
use octocode_contract_types::{
    ErrorCode, LocalFetchQuery, LocalFetchQueryContent0View, LocalFetchQueryContentRanges,
    SourceLineRange,
};
use octocode_engine::num::saturating_u64;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::policy::path::PathPolicy;
use serde_json::json;
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::time::Duration;

/// The capture file inside its content-addressed directory.
const CAPTURE_FILE: &str = "source.txt";

/// The runtime's URL capture storage.
pub(in crate::source_capture) struct Store<'a> {
    root: PathBuf,
    ttl: Duration,
    paths: &'a PathPolicy,
    /// The captures' byte budget, held at each write ([`Self::save_bytes`]).
    budget: u64,
    /// The captures' bytes as this store last counted them, plus what it
    /// wrote since: a row that saves several captures walks the directory
    /// once, and again only when its count passes the budget. Another
    /// process's writes meanwhile are its own walk's to count.
    held: std::cell::Cell<Option<u64>>,
}

#[cfg(test)]
thread_local! {
    /// Walks of the captures' directory on this thread ([`Store::save_bytes`]).
    pub(super) static WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'a> Store<'a> {
    /// The storage, when a capture can be saved and read back here.
    pub(in crate::source_capture) fn open(
        dispatcher: &'a dyn SourceReader,
    ) -> Result<Self, ClassificationError> {
        if !octocode_runtime_base::config::is_persistent_storage_enabled(
            &dispatcher.config().resolved,
        ) {
            return Err(ClassificationError::new(
                ErrorCode::ClassificationContextUnavailable,
                "URL and image captures need persistent storage to save the exact evidence; storage.mode is memory.",
                "Set storage.mode persistent for URL and image captures; literal content and localFetch or ghGetFileContent sources still work here.",
            ));
        }
        let reader = ToolId::LocalFetch.as_str();
        if !dispatcher.availability().is_available(reader) {
            return Err(ClassificationError::new(
                ErrorCode::ClassificationContextUnavailable,
                format!(
                    "Source capture storage requires {reader}, which is not available in this runtime."
                ),
                "Enable localFetch for source capture storage.",
            ));
        }
        Self::at(
            capture_root(dispatcher.home()),
            // Capture retention: each capture publishes it as
            // `expiresAt`; the daily cache sweep removes captures older.
            dispatcher.limits().capture_ttl,
            dispatcher.paths(),
            // URL captures' share of the total persistent disk budget.
            octocode_runtime_base::cache::CacheConfig::url_captures().disk_bytes,
        )
    }

    pub(super) fn at(
        root: PathBuf,
        ttl: Duration,
        paths: &'a PathPolicy,
        budget: u64,
    ) -> Result<Self, ClassificationError> {
        // The policy judges the directory itself, so it must exist: an
        // allowed root's missing parents are not inside that root.
        let outside = |_| {
            ClassificationError::new(
                ErrorCode::ClassificationContextUnavailable,
                "The capture directory is outside the local path policy.",
                "Supply the page text as content.",
            )
        };
        octocode_io::atomic::create_private_dir_all(&root).map_err(|_| {
            ClassificationError::new(
                ErrorCode::ClassificationContextUnavailable,
                "The capture directory could not be created.",
                "Check that the Octocode home is writable, or supply the text as content.",
            )
        })?;
        paths.validate(&root).map_err(outside)?;
        Ok(Self {
            root,
            ttl,
            paths,
            budget,
            held: std::cell::Cell::new(None),
        })
    }

    /// Save the selection immutably and build its state, provenance and
    /// read lead.
    pub(super) fn save(&self, selection: Selection) -> Result<Captured, ClassificationError> {
        let bytes = selection.text.as_bytes();
        let saved = self.save_bytes(bytes, CAPTURE_FILE)?;
        let snapshot = saved["sourceDigest"].as_str().unwrap_or_default();
        let file = saved["path"].as_str().unwrap_or_default();
        let lines = selection.text.lines().count();
        let url = selection.url.as_str();
        let unreadable = |detail: String| {
            ClassificationError::new(
                ErrorCode::ClassificationContextUnavailable,
                format!("The saved capture cannot be read back: {detail}"),
                "Supply the page text as content.",
            )
        };
        let end_line = NonZeroU64::new(saturating_u64(lines))
            .ok_or_else(|| unreadable(format!("{file} has no lines")))?;
        let read = LocalFetchQueryContentRanges {
            block: None,
            limit: None,
            path: file
                .try_into()
                .map_err(|error| unreadable(format!("{error}")))?,
            ranges: vec![SourceLineRange {
                start_line: NonZeroU64::MIN,
                end_line: Some(end_line),
            }],
            read_progress: None,
            snapshot: Some(
                snapshot
                    .parse()
                    .map_err(|error| unreadable(format!("{error}")))?,
            ),
            view: Some(LocalFetchQueryContent0View::Content),
        };
        let read = octocode_runtime_base::response::result::Continuation::continued_query(
            LocalFetchQuery::from(read),
        )
        .build();
        Ok(Captured {
            read_chars: selection.text.chars().count(),
            // A URL capture is a saved file this runtime keeps.
            read_pages: false,
            state: json!({
                "source": { "url": url, "section": selection.section },
                "text": selection.text,
            }),
            read,
            source: Some(
                json!({ "url": url, "sourceDigest": snapshot, "path": file, "expiresAt": saved["expiresAt"] }),
            ),
            pin: None,
        })
    }

    /// Save exact source bytes without interpreting them as text. Images
    /// share the existing immutable capture storage, authorization and TTL.
    pub(in crate::source_capture) fn save_bytes(
        &self,
        bytes: &[u8],
        name: &str,
    ) -> Result<serde_json::Value, ClassificationError> {
        let snapshot = octocode_engine::digest::sha256(bytes);
        let directory = self.root.join(&snapshot);
        let file = directory.join(name);
        let unsaved = |_| {
            ClassificationError::new(
                ErrorCode::ClassificationContextUnavailable,
                "The captured source could not be saved; nothing was judged.",
                "Check that the Octocode home is writable.",
            )
        };
        // The same bytes saved again add none: the address is their digest.
        let added = match std::fs::symlink_metadata(&file) {
            Ok(meta) if meta.len() == saturating_u64(bytes.len()) => 0,
            _ => saturating_u64(bytes.len()),
        };
        octocode_io::atomic::create_private_dir_all(&directory).map_err(unsaved)?;
        octocode_io::atomic::write_atomic(&file, bytes, false).map_err(unsaved)?;
        // The captures' byte budget holds at each write, not only at the
        // daily sweep: the oldest captures go first, never this one. The
        // directory is walked when this store has not counted it yet or its
        // count passes the budget ([`Self::held`]).
        let held = match self.held.get() {
            Some(held) if held.saturating_add(added) <= self.budget => held.saturating_add(added),
            _ => {
                #[cfg(test)]
                WALKS.with(|walks| walks.set(walks.get() + 1));
                octocode_runtime_base::cache::cap_entries(&self.root, self.budget, Some(&directory))
            }
        };
        self.held.set(Some(held));
        let readable = self.paths.validate_read(&file).map_err(|_| {
            ClassificationError::new(
                ErrorCode::ClassificationContextUnavailable,
                "The saved capture is not readable under the local path policy.",
                "Supply the page text as content.",
            )
        })?;
        let expires_at = octocode_runtime_base::civil_date::iso8601_millis_after(self.ttl);
        Ok(json!({"path": readable.canonical, "sourceDigest": snapshot, "expiresAt": expires_at}))
    }
}
