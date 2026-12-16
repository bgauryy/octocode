//! What every reader of one settled snapshot shares besides its layout: the
//! source catalog (`SRCE`), origin blocks (`SRCO`) and declaration blocks
//! (`DECL`), each read, authenticated and checked by the first reader that
//! needs it and then kept under the snapshot's layout key, within the
//! process memory budget, while the graph's stamp holds. A later query of
//! the snapshot renders its declarations and origins without reading them.
use super::super::sources::OriginBlock;
use super::DeclarationRec;
use octocode_engine::stamp::{Link, Proof};
use octocode_engine::text::analysis::SourceDescriptors;
use octocode_tools_shared::page_memo::{PageMemo, Proven};
use std::path::PathBuf;
use std::sync::Arc;

static CATALOGS: PageMemo<Proven<SourceDescriptors>> = PageMemo::reusable();
static ORIGINS: PageMemo<Proven<OriginBlock>> = PageMemo::reusable();
static DECLARATIONS: PageMemo<Proven<Vec<DeclarationRec>>> = PageMemo::reusable();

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
    /// Settled when captured: what the reader reads is kept under it.
    Settled(Proof),
    /// Unknown or unsettled: nothing the reader reads is kept.
    Unsettled,
}

impl Shared {
    pub(super) fn new(graph: PathBuf, key: String) -> Self {
        Self {
            graph,
            key,
            stamp: Stamp::Uncaptured,
        }
    }

    /// The proof that authorizes keeping what this reader reads from now
    /// on, captured before its first such read; unknown or unsettled stamps
    /// authorize nothing.
    pub(super) fn proof(&mut self) -> Option<Proof> {
        if matches!(self.stamp, Stamp::Uncaptured) {
            self.stamp = match Proof::capture(
                [self.graph.clone()],
                Link::Follow,
                Some(octocode_engine::stamp::settle_clock()),
            )
            .filter(Proof::holds)
            {
                Some(proof) => Stamp::Settled(proof),
                None => Stamp::Unsettled,
            };
        }
        match &self.stamp {
            Stamp::Settled(proof) => Some(proof.clone()),
            Stamp::Uncaptured | Stamp::Unsettled => None,
        }
    }

    fn block_key(&self, tag: [u8; 4], index: usize) -> String {
        format!("{}:{}:{index}", self.key, String::from_utf8_lossy(&tag))
    }

    /// The snapshot's checked catalog when a reader kept it.
    pub(super) fn catalog(&self) -> Option<Arc<SourceDescriptors>> {
        CATALOGS.current(&self.key, "")
    }

    /// Keeps the checked catalog, read under `proof`, for later readers.
    pub(super) fn keep_catalog(&self, proof: Option<Proof>, catalog: &Arc<SourceDescriptors>) {
        if let Some(proof) = proof {
            let weight =
                octocode_engine::json_size::bytes_or(&**catalog, 0).saturating_add(proof.weight());
            CATALOGS.put_proven(
                self.key.clone(),
                String::new(),
                weight,
                proof,
                Arc::clone(catalog),
            );
        }
    }

    /// `SRCO` block `index` when a reader kept it.
    pub(super) fn origins(&self, index: usize) -> Option<Arc<OriginBlock>> {
        ORIGINS.current(&self.block_key(*b"SRCO", index), "")
    }

    /// Keeps checked `SRCO` block `index`, read under `proof`.
    pub(super) fn keep_origins(
        &self,
        proof: Option<Proof>,
        index: usize,
        block: &Arc<OriginBlock>,
    ) {
        if let Some(proof) = proof {
            let weight = block.weight().saturating_add(proof.weight());
            ORIGINS.put_proven(
                self.block_key(*b"SRCO", index),
                String::new(),
                weight,
                proof,
                Arc::clone(block),
            );
        }
    }

    /// `DECL` block `index` when a reader kept it.
    pub(super) fn declarations(&self, index: usize) -> Option<Arc<Vec<DeclarationRec>>> {
        DECLARATIONS.current(&self.block_key(*b"DECL", index), "")
    }

    /// Keeps checked `DECL` block `index`, read under `proof`.
    pub(super) fn keep_declarations(
        &self,
        proof: Option<Proof>,
        index: usize,
        declarations: &Arc<Vec<DeclarationRec>>,
    ) {
        if let Some(proof) = proof {
            let weight = declarations
                .len()
                .saturating_mul(std::mem::size_of::<DeclarationRec>())
                .saturating_add(proof.weight());
            DECLARATIONS.put_proven(
                self.block_key(*b"DECL", index),
                String::new(),
                weight,
                proof,
                Arc::clone(declarations),
            );
        }
    }
}
