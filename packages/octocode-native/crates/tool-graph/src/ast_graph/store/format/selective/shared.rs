//! What every reader of one settled snapshot shares besides its layout: the
//! source catalog (`SRCE`), origin blocks (`SRCO`) and declaration blocks
//! (`DECL`), each read, authenticated and checked by the first reader that
//! needs it and then kept under the snapshot's layout key, within the
//! process memory budget, while the graph's stamp holds. A later query of
//! the snapshot renders its declarations and origins without reading them.
use super::super::sources::OriginBlock;
use super::DeclarationRec;
use crate::ast_graph::store::snapshots::SnapshotVerify;
use octocode_engine::stamp::Proof;
use octocode_engine::text::analysis::SourceDescriptors;
use octocode_tools_shared::page_memo::{PageMemo, Proven};
use std::path::PathBuf;
use std::sync::Arc;

struct Verified<T> {
    value: Arc<T>,
    verify: Arc<SnapshotVerify>,
}

static CATALOGS: PageMemo<Proven<Verified<SourceDescriptors>>> = PageMemo::reusable();
static ORIGINS: PageMemo<Proven<Verified<OriginBlock>>> = PageMemo::reusable();
static DECLARATIONS: PageMemo<Proven<Verified<Vec<DeclarationRec>>>> = PageMemo::reusable();

#[cfg(test)]
thread_local! {
    static READS: std::cell::RefCell<Vec<(String, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `work`'s result and the sections and record blocks it read on this
/// thread, in order: each one's tag and stored length.
#[cfg(test)]
pub(crate) fn reads_during<R>(work: impl FnOnce() -> R) -> (R, Vec<(String, u64)>) {
    let before = READS.with(|reads| reads.borrow().len());
    let result = work();
    let read = READS.with(|reads| reads.borrow()[before..].to_vec());
    (result, read)
}

/// Records that `length` bytes of `tag` were read from the file.
#[cfg(test)]
pub(super) fn note_read(tag: [u8; 4], length: u64) {
    READS.with(|reads| {
        reads
            .borrow_mut()
            .push((String::from_utf8_lossy(&tag).into_owned(), length));
    });
}

/// One reader's access to what its snapshot's readers share.
#[derive(Debug)]
pub(super) struct Shared {
    graph: PathBuf,
    /// The reader's layout key: the graph's path and directory digest.
    key: String,
    /// Captured before the reader's first read of a shareable record, so it
    /// covers every such read.
    stamp: Stamp,
}

/// What a reader's graph stamp authorizes it to keep.
#[derive(Debug)]
enum Stamp {
    /// Not captured yet: the reader has read nothing shareable.
    Uncaptured,
    /// Captured: what the reader reads is kept under its proof and unsettled
    /// byte verifier.
    Ready(Proof, Arc<SnapshotVerify>),
    /// Unknown or unreadable: nothing the reader reads is kept.
    Unavailable,
}

impl Shared {
    pub(super) fn new(graph: PathBuf, key: String) -> Self {
        Self {
            graph,
            key,
            stamp: Stamp::Uncaptured,
        }
    }

    /// The proof and unsettled-byte verifier authorizing keeping what this
    /// reader reads from now on, captured before its first such read.
    pub(super) fn proof(&mut self) -> Option<(Proof, Arc<SnapshotVerify>)> {
        if matches!(self.stamp, Stamp::Uncaptured) {
            let limit = crate::ast_graph::limits::LIMITS.snapshot_bytes as u64;
            self.stamp = match SnapshotVerify::capture_single(&self.graph, None, limit) {
                Some((proof, verify)) => Stamp::Ready(proof, Arc::new(verify)),
                None => Stamp::Unavailable,
            };
        }
        match &self.stamp {
            Stamp::Ready(proof, verify) => Some((proof.clone(), Arc::clone(verify))),
            Stamp::Uncaptured | Stamp::Unavailable => None,
        }
    }

    fn block_key(&self, tag: [u8; 4], index: usize) -> String {
        format!("{}:{}:{index}", self.key, String::from_utf8_lossy(&tag))
    }

    fn current<T: Send + Sync + 'static>(
        memo: &PageMemo<Proven<Verified<T>>>,
        key: &str,
    ) -> Option<Arc<T>> {
        let hit = memo.current(key, "")?;
        if hit.verify.holds() {
            Some(Arc::clone(&hit.value))
        } else {
            memo.evict(key);
            None
        }
    }

    /// The snapshot's checked catalog when a reader kept it.
    pub(super) fn catalog(&self) -> Option<Arc<SourceDescriptors>> {
        Self::current(&CATALOGS, &self.key)
    }

    /// Keeps the checked catalog, read under `proof`, for later readers.
    pub(super) fn keep_catalog(
        &self,
        proof: Option<(Proof, Arc<SnapshotVerify>)>,
        catalog: &Arc<SourceDescriptors>,
    ) {
        if let Some((proof, verify)) = proof {
            let weight = octocode_engine::json_size::bytes_or(&**catalog, 0)
                .saturating_add(proof.weight())
                .saturating_add(verify.weight());
            CATALOGS.put_proven(
                self.key.clone(),
                String::new(),
                weight,
                proof,
                Arc::new(Verified {
                    value: Arc::clone(catalog),
                    verify,
                }),
            );
        }
    }

    /// `SRCO` block `index` when a reader kept it.
    pub(super) fn origins(&self, index: usize) -> Option<Arc<OriginBlock>> {
        Self::current(&ORIGINS, &self.block_key(*b"SRCO", index))
    }

    /// Keeps checked `SRCO` block `index`, read under `proof`.
    pub(super) fn keep_origins(
        &self,
        proof: Option<(Proof, Arc<SnapshotVerify>)>,
        index: usize,
        block: &Arc<OriginBlock>,
    ) {
        if let Some((proof, verify)) = proof {
            let weight = block
                .weight()
                .saturating_add(proof.weight())
                .saturating_add(verify.weight());
            ORIGINS.put_proven(
                self.block_key(*b"SRCO", index),
                String::new(),
                weight,
                proof,
                Arc::new(Verified {
                    value: Arc::clone(block),
                    verify,
                }),
            );
        }
    }

    /// `DECL` block `index` when a reader kept it.
    pub(super) fn declarations(&self, index: usize) -> Option<Arc<Vec<DeclarationRec>>> {
        Self::current(&DECLARATIONS, &self.block_key(*b"DECL", index))
    }

    /// Keeps checked `DECL` block `index`, read under `proof`.
    pub(super) fn keep_declarations(
        &self,
        proof: Option<(Proof, Arc<SnapshotVerify>)>,
        index: usize,
        declarations: &Arc<Vec<DeclarationRec>>,
    ) {
        if let Some((proof, verify)) = proof {
            let weight = declarations
                .len()
                .saturating_mul(std::mem::size_of::<DeclarationRec>())
                .saturating_add(proof.weight())
                .saturating_add(verify.weight());
            DECLARATIONS.put_proven(
                self.block_key(*b"DECL", index),
                String::new(),
                weight,
                proof,
                Arc::new(Verified {
                    value: Arc::clone(declarations),
                    verify,
                }),
            );
        }
    }
}
