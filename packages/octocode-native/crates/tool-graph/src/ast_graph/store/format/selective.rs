//! File-backed snapshot access. Only authenticated, requested bodies are decoded.
use super::*;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use std::collections::{BTreeMap, BTreeSet};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
};

mod evidence_pages;
mod lookup;
mod records;
mod shared;
#[cfg(test)]
mod validation;
mod witness_records;
use lookup::Degrees;
pub(super) use lookup::{encode_lookup, validate_indexes, validate_lookup};
#[cfg(test)]
pub(crate) use shared::reads_during;
#[cfg(test)]
pub(crate) use validation::full_validation;

#[cfg(test)]
thread_local! {
    static TOPOLOGY_DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `work`'s result and the topologies it decoded on this thread.
#[cfg(test)]
pub(crate) fn topology_decodes_during<R>(work: impl FnOnce() -> R) -> (R, usize) {
    let before = TOPOLOGY_DECODES.with(std::cell::Cell::get);
    let result = work();
    (result, TOPOLOGY_DECODES.with(std::cell::Cell::get) - before)
}

#[derive(Clone, Debug)]
struct SectionRef {
    offset: u64,
    len: u64,
    digest: [u8; 32],
}

/// A snapshot's section directory and record block directories: verified
/// once, then shared by every reader of the same file.
type SectionDirectory = std::sync::Arc<BTreeMap<[u8; 4], SectionRef>>;
type BlockDirectories = std::sync::Arc<BTreeMap<[u8; 4], (usize, Vec<blocks::Block>)>>;

#[derive(Debug)]
struct VerifiedLayout {
    sections: SectionDirectory,
    blocks: BlockDirectories,
    checked: BTreeSet<([u8; 4], Option<usize>)>,
    bytes_read: u64,
    snapshot_bytes: u64,
    verify: crate::ast_graph::store::snapshots::SnapshotVerify,
}

impl VerifiedLayout {
    fn weight(&self) -> usize {
        std::mem::size_of::<Self>()
            .saturating_add(self.sections.len().saturating_mul(64))
            .saturating_add(
                self.blocks
                    .values()
                    .map(|(_, entries)| {
                        entries
                            .len()
                            .saturating_mul(std::mem::size_of::<blocks::Block>())
                    })
                    .fold(0usize, usize::saturating_add),
            )
            .saturating_add(self.checked.len().saturating_mul(24))
            .saturating_add(self.verify.weight())
    }
}

#[derive(Debug)]
pub(crate) struct SnapshotReader {
    file: File,
    sections: SectionDirectory,
    blocks: BlockDirectories,
    checked: BTreeSet<([u8; 4], Option<usize>)>,
    degrees: Vec<Degrees>,
    /// Decoded `NODE` blocks by index: a point answer reads a row's block
    /// and its file's and parent's blocks, each decoded and checked once.
    node_cache: BTreeMap<usize, Vec<NodeRec>>,
    declaration_cache: Option<(usize, std::sync::Arc<Vec<DeclarationRec>>)>,
    sources: Option<sources::SourceTable>,
    /// The catalog and record blocks this snapshot's readers share.
    shared: shared::Shared,
    pub(crate) bytes_read: u64,
    snapshot_bytes: u64,
    decoded_nodes: usize,
    decoded_edges: usize,
    decoded_occurrences: usize,
    point: bool,
    /// Set by [`Self::evidence_tables`]: evidence strings are read per block.
    evidence: Option<evidence_pages::EvidenceStrings>,
}

impl SnapshotReader {
    pub(crate) fn open(
        path: &std::path::Path,
        expected: &str,
        cancel: &dyn CancellationCheck,
    ) -> Result<Self, String> {
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        if size > LIMITS.snapshot_bytes as u64 {
            return Err("graph exceeds snapshot byte limit; narrow the ingest scope".into());
        }
        static LAYOUTS: octocode_tools_shared::page_memo::PageMemo<
            octocode_tools_shared::page_memo::Proven<VerifiedLayout>,
        > = octocode_tools_shared::page_memo::PageMemo::reusable();
        let mut key_hasher = octocode_engine::digest::HashWriter::default();
        key_hasher.update(path.as_os_str().as_encoded_bytes());
        key_hasher.update([0]);
        key_hasher.update(expected);
        let layout_key = hex::encode(key_hasher.finalize());
        if let Some(layout) = LAYOUTS.current(&layout_key, "") {
            if layout.snapshot_bytes == size && layout.verify.holds() {
                cancel.check()?;
                return Ok(Self {
                    file,
                    sections: std::sync::Arc::clone(&layout.sections),
                    blocks: std::sync::Arc::clone(&layout.blocks),
                    checked: layout.checked.clone(),
                    degrees: Vec::new(),
                    node_cache: BTreeMap::new(),
                    declaration_cache: None,
                    sources: None,
                    shared: shared::Shared::new(path.to_path_buf(), layout_key),
                    bytes_read: layout.bytes_read,
                    snapshot_bytes: size,
                    decoded_nodes: 0,
                    decoded_edges: 0,
                    decoded_occurrences: 0,
                    point: false,
                    evidence: None,
                });
            }
            LAYOUTS.evict(&layout_key);
        }
        let proof = octocode_engine::stamp::Proof::capture(
            [path.to_path_buf()],
            octocode_engine::stamp::Link::Follow,
            None,
        );
        let mut header = [0; HEADER_LEN];
        file.read_exact(&mut header).map_err(|e| e.to_string())?;
        if &header[..8] != MAGIC {
            return Err("not an octocode graph (bad magic)".into());
        }
        let mut r = Reader::new(&header[8..], "header");
        let version = r.fixed_u32()?;
        if version != FORMAT_VERSION {
            return Err(format!(
                "graph format v{version} is not supported (v{FORMAT_VERSION}); rebuild it with graphBuild"
            ));
        }
        let count = r.fixed_u32()? as usize;
        if count > MAX_SECTIONS {
            return Err("graph section count exceeds format limit".into());
        }
        let expected_header = r.take(32)?;
        let mut directory = vec![0; count * TABLE_ENTRY_LEN];
        file.read_exact(&mut directory).map_err(|e| e.to_string())?;
        let digest = octocode_engine::digest::sha256_digest(&directory);
        if digest.as_slice() != expected_header || hex::encode(digest) != expected {
            return Err("graph directory checksum does not match its manifest".into());
        }
        let mut r = Reader::new(&directory, "directory");
        let mut sections = BTreeMap::new();
        let mut next = (HEADER_LEN + directory.len()).next_multiple_of(8) as u64;
        for _ in 0..count {
            let mut tag = [0; 4];
            tag.copy_from_slice(r.take(4)?);
            let offset = r.fixed_u64()?;
            let len = r.fixed_u64()?;
            let mut digest = [0; 32];
            digest.copy_from_slice(r.take(32)?);
            if offset != next {
                return Err("graph sections overlap or contain unindexed bytes".into());
            }
            next = offset
                .checked_add(len.checked_add(7).ok_or("section length overflow")? & !7)
                .filter(|end| *end <= size)
                .ok_or("graph section exceeds file")?;
            if sections
                .insert(
                    tag,
                    SectionRef {
                        offset,
                        len,
                        digest,
                    },
                )
                .is_some()
            {
                return Err("graph section tag is duplicated".into());
            }
        }
        if next != size {
            return Err("graph has trailing unindexed bytes".into());
        }
        let mut reader = Self {
            file,
            sections: std::sync::Arc::new(sections),
            blocks: std::sync::Arc::default(),
            checked: BTreeSet::new(),
            degrees: Vec::new(),
            node_cache: BTreeMap::new(),
            declaration_cache: None,
            sources: None,
            shared: shared::Shared::new(path.to_path_buf(), layout_key.clone()),
            bytes_read: (HEADER_LEN + directory.len()) as u64,
            snapshot_bytes: size,
            decoded_nodes: 0,
            decoded_edges: 0,
            decoded_occurrences: 0,
            point: false,
            evidence: None,
        };
        let mut blocks = BTreeMap::new();
        for tag in [*b"NODE", *b"DECL", *b"STRE", *b"SRCO"] {
            let section = reader
                .sections
                .get(&tag)
                .ok_or("graph record section is missing")?;
            let (offset, len, digest) = (section.offset, section.len, section.digest);
            let prefix = reader.read_at(offset, blocks::PREFIX as u64, cancel)?;
            let length = blocks::directory_len(&prefix)?;
            if length as u64 > len {
                return Err("graph block directory exceeds section".into());
            }
            let directory = reader.read_at(offset, length as u64, cancel)?;
            if octocode_engine::digest::sha256_digest(&directory).as_slice() != digest {
                return Err("graph block directory checksum mismatch".into());
            }
            let parsed = blocks::parse(&directory, len)?;
            blocks::validate_ranges(&tag, &parsed.1, parsed.0)?;
            blocks.insert(tag, parsed);
            reader.checked.insert((tag, None));
        }
        reader.blocks = std::sync::Arc::new(blocks);
        if let Some(proof) = proof
            && let Some(verify) = crate::ast_graph::store::snapshots::SnapshotVerify::from_proof(
                proof.clone(),
                &[(path, None, LIMITS.snapshot_bytes as u64)],
            )
        {
            let layout = std::sync::Arc::new(VerifiedLayout {
                sections: std::sync::Arc::clone(&reader.sections),
                blocks: std::sync::Arc::clone(&reader.blocks),
                checked: reader.checked.clone(),
                bytes_read: reader.bytes_read,
                snapshot_bytes: reader.snapshot_bytes,
                verify,
            });
            let weight = layout.weight().saturating_add(proof.weight());
            LAYOUTS.put_proven(layout_key, String::new(), weight, proof, layout);
        }
        Ok(reader)
    }

    /// Compare the complete newly encoded graph with a retained payload.
    /// Only FSTM, the optional final file-stamp optimization, may differ.
    /// A different stamp causes readers to check the identical FDIG digest.
    /// Compare bodies too: authenticated directories alone cannot rule out
    /// damage inside a retained block that a selective read never visited.
    pub(in crate::ast_graph::store) fn same_evidence(
        &mut self,
        fresh: &mut Self,
        cancel: &dyn CancellationCheck,
    ) -> Result<bool, String> {
        // Settling may change the size of FSTM or omit its directory
        // entry entirely, moving every other section in the file.
        let retained_sections = std::sync::Arc::clone(&self.sections);
        let fresh_sections = std::sync::Arc::clone(&fresh.sections);
        let evidence_count = |sections: &SectionDirectory| {
            sections.len() - usize::from(sections.contains_key(b"FSTM"))
        };
        if evidence_count(&retained_sections) != evidence_count(&fresh_sections) {
            return Ok(false);
        }
        for (tag, section) in retained_sections.iter() {
            if tag == b"FSTM" {
                self.section(*tag, cancel)?;
                continue;
            }
            let Some(other) = fresh_sections.get(tag) else {
                return Ok(false);
            };
            if section.len != other.len || section.digest != other.digest {
                return Ok(false);
            }
            let mut at = 0;
            while at < section.len {
                let count = (section.len - at).min(64 * 1024);
                if self.read_at(section.offset + at, count, cancel)?
                    != fresh.read_at(other.offset + at, count, cancel)?
                {
                    return Ok(false);
                }
                at += count;
            }
        }
        Ok(true)
    }

    /// Whether `self` and `other` read one verified layout, not copies.
    #[cfg(test)]
    pub(crate) fn shares_layout(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.sections, &other.sections)
            && std::sync::Arc::ptr_eq(&self.blocks, &other.blocks)
    }

    fn read_at(
        &mut self,
        offset: u64,
        length: u64,
        cancel: &dyn CancellationCheck,
    ) -> Result<Vec<u8>, String> {
        if offset
            .checked_add(length)
            .is_none_or(|end| end > self.snapshot_bytes)
        {
            return Err("graph read exceeds snapshot".into());
        }
        let mut bytes =
            vec![0; usize::try_from(length).map_err(|_| "graph read length overflows")?];
        self.file
            .seek(SeekFrom::Start(offset))
            .map_err(|e| e.to_string())?;
        for chunk in bytes.chunks_mut(64 * 1024) {
            cancel.check()?;
            self.file.read_exact(chunk).map_err(|e| e.to_string())?;
            self.bytes_read += chunk.len() as u64;
        }
        Ok(bytes)
    }

    fn section(&mut self, tag: [u8; 4], cancel: &dyn CancellationCheck) -> Result<Vec<u8>, String> {
        let section = self
            .sections
            .get(&tag)
            .ok_or_else(|| format!("graph section {} is missing", String::from_utf8_lossy(&tag)))?;
        let (offset, len, digest) = (section.offset, section.len, section.digest);
        #[cfg(test)]
        shared::note_read(tag, len);
        let bytes = self.read_at(offset, len, cancel)?;
        if blocks::digest(&tag, &bytes)? != digest {
            return Err("graph section checksum mismatch".into());
        }
        self.checked.insert((tag, None));
        if blocks::sealed(&tag) && !blocks::blocked(&tag) {
            return blocks::open(&bytes);
        }
        Ok(bytes)
    }

    fn record_block(
        &mut self,
        tag: [u8; 4],
        index: usize,
        cancel: &dyn CancellationCheck,
    ) -> Result<Vec<u8>, String> {
        let block = &self.blocks[&tag].1[index];
        let (offset, len, count, digest) = (
            self.sections[&tag].offset + block.offset,
            block.len,
            block.count,
            block.digest,
        );
        #[cfg(test)]
        shared::note_read(tag, len);
        let bytes = self.read_at(offset, len, cancel)?;
        if octocode_engine::digest::sha256_digest(&bytes).as_slice() != digest {
            return Err("graph record block checksum mismatch".into());
        }
        let bytes = if blocks::sealed(&tag) {
            blocks::open(&bytes)?
        } else {
            bytes
        };
        self.checked.insert((tag, Some(index)));
        let mut out = Vec::with_capacity(bytes.len() + 5);
        writer::put(&mut out, u64::from(count));
        out.extend(bytes);
        Ok(out)
    }

    pub(crate) fn is_point(&self) -> bool {
        self.point
    }

    pub(crate) fn topology_tables(
        &mut self,
        cancel: &dyn CancellationCheck,
    ) -> Result<GraphTables, FormatError> {
        #[cfg(test)]
        TOPOLOGY_DECODES.with(|decodes| decodes.set(decodes.get() + 1));
        let mut sections = BTreeMap::new();
        let tags = self.sections.keys().copied().collect::<Vec<_>>();
        for tag in tags {
            // Evidence is authenticated and decoded only for the records an
            // answer renders. Topology traversals need none of these bodies,
            // and no lookup entry: they render nodes, edges and degrees from
            // the node and edge records.
            if matches!(
                &tag,
                b"STRE" | b"WITN" | b"UNRS" | b"SRCE" | b"SRCO" | b"DECL" | b"LOOK"
            ) {
                continue;
            }
            let bytes = self.section(tag, cancel)?;
            let bytes = if blocks::blocked(&tag) {
                let flat = blocks::unpack(&tag, &bytes)?;
                for index in 0..self.blocks[&tag].1.len() {
                    self.checked.insert((tag, Some(index)));
                }
                flat
            } else {
                bytes
            };
            sections.insert(tag, std::borrow::Cow::Owned(bytes));
        }
        let tables = reader::decode_tables(&Sections(sections), reader::Scope::Topology, cancel)?;
        self.decoded_nodes = tables.nodes.len();
        self.decoded_edges = tables.edges.len();
        Ok(tables)
    }

    /// Checks the lookup section against topology `t` from
    /// [`Self::topology_tables`]: a topology answer never reads it, but point
    /// answers render its degrees, so a snapshot kept for reuse proves it
    /// first.
    pub(crate) fn check_lookup(
        &mut self,
        t: &GraphTables,
        cancel: &dyn CancellationCheck,
    ) -> Result<(), String> {
        let bytes = self.section(*b"LOOK", cancel)?;
        lookup::check_lookup(Reader::new(&bytes, "LOOK"), t)
    }

    /// The snapshot's string dictionaries alone: the record strings
    /// (`STRS`) and the evidence strings (`STRE`), each sorted as the writer
    /// stores it (the reader checks the order).
    pub(crate) fn dictionaries(
        &mut self,
        cancel: &dyn CancellationCheck,
    ) -> Result<[Strings; 2], String> {
        let mut records = GraphTables::default();
        read_strings(
            &mut Reader::new(&self.section(*b"STRS", cancel)?, "STRS"),
            &mut records,
            &LIMITS,
        )?;
        let evidence_section = self.section(*b"STRE", cancel)?;
        let flat = blocks::unpack(b"STRE", &evidence_section)?;
        for index in 0..self.blocks[b"STRE"].1.len() {
            self.checked.insert((*b"STRE", Some(index)));
        }
        let mut evidence = GraphTables::default();
        read_strings(&mut Reader::new(&flat, "STRE"), &mut evidence, &LIMITS)?;
        Ok([records.strings, evidence.strings])
    }

    pub(crate) fn point_tables(
        &mut self,
        keep_degrees: bool,
        cancel: &dyn CancellationCheck,
    ) -> Result<GraphTables, FormatError> {
        self.point = true;
        let mut t = GraphTables::default();
        read_strings(
            &mut Reader::new(&self.section(*b"STRS", cancel)?, "STRS"),
            &mut t,
            &LIMITS,
        )?;
        let (nodes, degrees) =
            lookup::read_lookup(&self.section(*b"LOOK", cancel)?, &t, keep_degrees)?;
        if nodes.len() != self.blocks[b"NODE"].0 {
            return Err("graph lookup node count differs from records".into());
        }
        if self.blocks[b"DECL"]
            .1
            .last()
            .is_some_and(|block| block.last as usize >= nodes.len())
        {
            return Err("graph declaration directory references an absent node".into());
        }
        t.nodes = nodes;
        self.degrees = degrees;
        t.key_index = Reader::new(&self.section(*b"KEYX", cancel)?, "KEYX").var_vec()?;
        t.name_index = Reader::new(&self.section(*b"NAMX", cancel)?, "NAMX").var_vec()?;
        lookup::validate_indexes(&t)?;
        let mut files = BTreeMap::new();
        for tag in [*b"DIAG", *b"FDIG", *b"FSTM"] {
            if tag != *b"FSTM" || self.sections.contains_key(&tag) {
                files.insert(tag, std::borrow::Cow::Owned(self.section(tag, cancel)?));
            }
        }
        let string_count = t.string_bound()?;
        read_file_tables(&Sections(files), &mut t, string_count)?;

        Ok(t)
    }

    /// The source table, authenticated and decoded on first use: a point
    /// lookup that renders no declaration or origin never reads it.
    pub(crate) fn sources(
        &mut self,
        cancel: &dyn CancellationCheck,
    ) -> Result<&sources::SourceTable, String> {
        if self.sources.is_none() {
            let origins = self.blocks[b"SRCO"].0;
            let table = match self.shared.catalog() {
                Some(catalog) => sources::SourceTable::sparse(catalog, origins),
                None => {
                    let proof = self.shared.proof();
                    let bytes = self.section(*b"SRCE", cancel)?;
                    let table = sources::read_catalog(&bytes, origins, cancel)?;
                    self.shared.keep_catalog(proof, &table.descriptors);
                    table
                }
            };
            self.sources = Some(table);
        }
        self.sources
            .as_ref()
            .ok_or_else(|| "graph source table is absent".into())
    }

    /// Reads and authenticates the `SRCO` block holding origin `reference`
    /// unless it is already loaded.
    pub(crate) fn load_origin(
        &mut self,
        reference: u32,
        cancel: &dyn CancellationCheck,
    ) -> Result<(), String> {
        if self.sources(cancel)?.has_origin(reference) {
            return Ok(());
        }
        let index = self.blocks[b"SRCO"]
            .1
            .iter()
            .position(|block| block.first <= reference && reference <= block.last)
            .ok_or("graph source origin reference is out of bounds")?;
        let (first, count) = {
            let block = &self.blocks[b"SRCO"].1[index];
            (block.first, block.count)
        };
        let block = match self.shared.origins(index) {
            Some(block) => block,
            None => {
                let proof = self.shared.proof();
                let bytes = self.record_block(*b"SRCO", index, cancel)?;
                // `record_block` prefixes the block's record count.
                let mut prefix = Reader::new(&bytes, "SRCO");
                prefix.var()?;
                let block = std::sync::Arc::new(
                    self.sources
                        .as_ref()
                        .ok_or("graph source table is absent")?
                        .read_origin_block(first, count, &bytes[prefix.at..], cancel)?,
                );
                self.shared.keep_origins(proof, index, &block);
                block
            }
        };
        self.sources
            .as_mut()
            .ok_or("graph source table is absent")?
            .insert_origin_block(first, block);
        Ok(())
    }

    pub(crate) fn degrees(&self, node: u32, incoming: bool) -> BTreeMap<&'static str, u64> {
        let degrees = &self.degrees[node as usize];
        let counts = if incoming {
            &degrees.incoming
        } else {
            &degrees.outgoing
        };
        EdgeKind::ALL
            .into_iter()
            .zip(counts)
            .filter(|(_, count)| **count != 0)
            .map(|(kind, count)| (kind.as_str(), u64::from(*count)))
            .collect()
    }
}
