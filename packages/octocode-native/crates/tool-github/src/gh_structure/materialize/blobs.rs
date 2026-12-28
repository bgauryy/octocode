//! Where a materialize call's file bytes come from besides one REST read per
//! file: blobs fetched through git by the ids the listing named, a wave at a
//! time. A wave is the files whose listed sizes add up to what the call may
//! read (at least one file), fetched in one transfer.
//!
//! Git is a faster way to the same bytes, never another outcome: each blob
//! reaches the writer as the read the REST path would have produced, and
//! anything git does not serve (git missing, a server that refuses the ids,
//! a blob it lacks) is read over REST, silently.
use super::*;
use crate::gh_git::blobs::{BlobSession, BlobSource, Frame};
use octocode_contract_types::ErrorCode;
use std::collections::HashMap;

/// What a wave brought back for one blob id.
pub(super) enum Fetched {
    Bytes(bytes::Bytes),
    /// Longer than the call may read.
    Oversized,
}

/// The git side of one materialize call.
pub(super) struct Blobs<'a> {
    /// Cleared once git cannot serve this call: the rest is read over REST.
    source: Option<&'a BlobSource>,
    source_id: Option<usize>,
    session: Option<BlobSession>,
}

impl<'a> Blobs<'a> {
    pub(super) fn new(source: Option<&'a BlobSource>) -> Self {
        Self {
            source,
            source_id: source.map(|source| std::ptr::from_ref(source).addr()),
            session: None,
        }
    }

    /// Stream `oids` in one wave, handing each decoded [`Frame`] (`0..`) to
    /// `on_frame` as it arrives off `git cat-file --batch` without buffering a
    /// whole `Vec<Frame>`. Returns `Ok(true)` when git served the wave, or
    /// `Ok(false)` when git is unavailable or refused the transfer (leaving the
    /// wave to REST). Fails only when the call itself ends (`Timeout`,
    /// `Cancelled`, or an `on_frame` error).
    pub(super) async fn stream_wave<F>(
        &mut self,
        owner: &str,
        repo: &str,
        oids: Vec<String>,
        limit: usize,
        mut on_frame: F,
    ) -> Result<bool, ProviderError>
    where
        F: FnMut(usize, Frame) -> Result<(), ProviderError> + Send,
    {
        let Some(source) = self.source.filter(|_| !oids.is_empty()) else {
            return Ok(false);
        };
        if self.session.is_none() {
            match source.open(owner, repo).await {
                Ok(session) => self.session = Some(session),
                Err(error) => {
                    self.refuse(&error)?;
                    return Ok(false);
                }
            }
        }
        let Some(session) = &self.session else {
            return Ok(false);
        };
        let mut callback_error: Option<ProviderError> = None;
        let outcome = session
            .stream_wave(oids, limit, |index, frame| {
                on_frame(index, frame).map_err(|error| {
                    let code = match error.kind {
                        ProviderErrorKind::Cancelled => ErrorCode::Cancelled,
                        ProviderErrorKind::Timeout => ErrorCode::Timeout,
                        _ => ErrorCode::ExecutionFailed,
                    };
                    let git_error = crate::gh_git::GitError::new(code, error.message.clone());
                    callback_error = Some(error);
                    git_error
                })
            })
            .await;
        if let Some(error) = callback_error {
            return Err(error);
        }
        match outcome {
            Ok(()) => Ok(true),
            Err(error) => {
                self.refuse(&error)?;
                Ok(false)
            }
        }
    }

    /// Fetch `oids` in one wave and return what came back; an id missing from
    /// the map is read over REST. Fails only when the call itself is over
    /// (cancelled or out of time), as a REST read would, after flushing any
    /// already-verified blobs streamed in this wave to the snapshot manifest.
    pub(super) async fn wave(
        &mut self,
        owner: &str,
        repo: &str,
        oids: Vec<String>,
        limit: usize,
    ) -> Result<HashMap<String, Fetched>, ProviderError> {
        let checkpoint = super::snapshot::checkpoint_for(self.source_id, owner, repo);
        let mut fetched = HashMap::with_capacity(oids.len());
        let outcome = self
            .stream_wave(owner, repo, oids, limit, |_, frame| {
                match frame {
                    Frame::Blob { oid, bytes } => {
                        let bytes: bytes::Bytes = bytes.into();
                        if let Some(checkpoint) = &checkpoint {
                            checkpoint.record_blob(&oid, &bytes)?;
                        }
                        fetched.insert(oid, Fetched::Bytes(bytes));
                    }
                    Frame::Oversized { oid, .. } => {
                        fetched.insert(oid, Fetched::Oversized);
                    }
                    Frame::Missing { .. } => {}
                }
                Ok(())
            })
            .await;
        match outcome {
            Ok(served) => {
                if let Some(checkpoint) = &checkpoint {
                    checkpoint.flush().await?;
                }
                if !served {
                    fetched.clear();
                }
                Ok(fetched)
            }
            Err(error) => {
                if let Some(checkpoint) = &checkpoint {
                    drop(checkpoint.flush().await);
                }
                Err(error)
            }
        }
    }

    /// Git did not serve the wave. The call ending is the call's failure; any
    /// other reason (git missing, a refused id, a failed transfer) leaves git
    /// off for the rest of the call, which reads over REST.
    fn refuse(&mut self, error: &crate::gh_git::GitError) -> Result<(), ProviderError> {
        let kind = match error.code {
            ErrorCode::Timeout => ProviderErrorKind::Timeout,
            ErrorCode::Cancelled => ProviderErrorKind::Cancelled,
            _ => {
                self.source = None;
                self.session = None;
                return Ok(());
            }
        };
        Err(ProviderError::new(kind, error.message.clone()))
    }
}

/// How many of `entries` make the next wave: files that read over the
/// network (not credential-named, not past `read_limit`) until their listed
/// sizes reach `read_limit`, at least one entry. Entries that need no read
/// (folders, withheld, oversized) ride along.
pub(super) fn wave_len(entries: &[TreeEntry], read_limit: usize) -> usize {
    let mut listed = 0_u64;
    for (index, entry) in entries.iter().enumerate() {
        let size = entry.size.unwrap_or(0);
        let reads = entry.kind == EntryKind::File
            && size <= read_limit as u64
            && !octocode_runtime_base::policy::discovery::is_sensitive_repository_file(&entry.path);
        if reads {
            listed += size;
        }
        if listed >= read_limit as u64 {
            return index + 1;
        }
    }
    entries.len()
}

#[cfg(test)]
mod tests;
