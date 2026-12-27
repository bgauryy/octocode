//! Encoding: varint writers and the deterministic, sectioned snapshot writer.
use super::*;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::response::result::ToolError;
mod publication;
pub(crate) use publication::write_for_publish;
#[cfg(test)]
use publication::write_snapshot;

// ── Encoding ────────────────────────────────────────────────────────────────

#[cfg(test)]
pub(super) struct Section {
    pub(super) tag: [u8; 4],
    pub(super) bytes: Vec<u8>,
}

pub(super) fn put(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// `NONE` → 0, otherwise `value + 1`.
pub(super) fn put_opt(out: &mut Vec<u8>, value: u32) {
    put(
        out,
        if value == NONE {
            0
        } else {
            u64::from(value) + 1
        },
    );
}

pub(super) fn zigzag(value: i64) -> u64 {
    ((value << 1) ^ (value >> 63)).cast_unsigned()
}

pub(super) fn varints(values: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 3 + 5);
    put(&mut out, values.len() as u64);
    for value in values {
        put(&mut out, u64::from(*value));
    }
    out
}

/// Serializes the snapshot. Returns `(bytes, directory SHA-256 hex)`; identical
/// tables always produce identical bytes.
#[cfg(test)]
pub(crate) fn encode(tables: &GraphTables) -> (Vec<u8>, String) {
    let encoder = Encoder::new(tables);
    encode_with(
        &encoder,
        &octocode_runtime_base::execution::cancel::NeverCancel,
    )
    .expect("fixture graph source correspondence encodes")
}

/// Publication must not create a snapshot that this format's reader rejects for size.
#[cfg(test)]
pub(crate) fn encode_for_publish(
    tables: &GraphTables,
    cancel: &dyn CancellationCheck,
) -> Result<(Vec<u8>, String), ToolError> {
    let encoder = checked_encoder(tables, &LIMITS, cancel)?;
    encode_with(&encoder, cancel)
}

#[cfg(test)]
pub(super) fn encode_with(
    encoder: &Encoder<'_>,
    cancel: &dyn CancellationCheck,
) -> Result<(Vec<u8>, String), ToolError> {
    let mut output = std::io::Cursor::new(Vec::new());
    let (_, digest) = write_snapshot(encoder, &mut output, &LIMITS, cancel)?;
    Ok((output.into_inner(), digest))
}

/// Count, then per file: node, size, modified, changed and inode varints.
pub(super) fn stamp_section(stamps: &[(u32, octocode_engine::stamp::SourceStamp)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(stamps.len() * 24 + 5);
    put(&mut out, stamps.len() as u64);
    for (node, stamp) in stamps {
        for value in [
            u64::from(*node),
            stamp.size,
            stamp.modified_ns,
            stamp.changed_ns,
            stamp.inode,
        ] {
            put(&mut out, value);
        }
    }
    out
}

/// The string dictionary every section references by id: record strings
/// (`texts[..records]`, section `STRS`) sorted before the strings only
/// occurrence evidence references (`STRE`), so a reader that skips
/// evidence also skips its text.
pub(super) struct Encoder<'t> {
    pub(super) tables: &'t GraphTables,
    pub(super) texts: Vec<&'t str>,
    pub(super) records: usize,
    /// Each table string id's dictionary id: every column reads one.
    sids: Vec<u32>,
    /// The dictionary id of the empty string, which an absent id names.
    empty: u32,
}

impl<'t> Encoder<'t> {
    pub(super) fn new(tables: &'t GraphTables) -> Self {
        let string_count = tables.strings.len();
        // 0 = unreferenced, 1 = record string (`STRS`), 2 = evidence-only (`STRE`).
        let mut mark = vec![0u8; string_count];
        let mut record_absent = false;
        let mut note_record = |id: u32| match mark.get_mut(id as usize) {
            Some(slot) => *slot = 1,
            None => record_absent = true,
        };
        for node in &tables.nodes {
            note_record(node.key);
            note_record(node.name);
            note_record(node.detail);
        }
        for edge in &tables.edges {
            note_record(edge.detail);
        }
        for decl in &tables.declarations {
            note_record(decl.occurrence);
            note_record(decl.source_digest);
            note_record(decl.test_identity);
            note_record(decl.assessment);
            if decl.params != NONE {
                note_record(decl.params);
            }
            if decl.returns != NONE {
                note_record(decl.returns);
            }
        }
        for diag in &tables.diagnostics {
            note_record(diag.file);
            note_record(diag.code);
            note_record(diag.message);
            if diag.import_kind != NONE {
                note_record(diag.import_kind);
            }
        }
        for (_, digest) in &tables.digests {
            note_record(*digest);
        }
        for (_, dir, name, meta) in &tables.components {
            note_record(*dir);
            note_record(*name);
            note_record(*meta);
        }
        for (_, rule) in &tables.entries {
            note_record(*rule);
        }

        let mut evidence_absent = false;
        let mut note_evidence = |id: u32| match mark.get_mut(id as usize) {
            Some(slot) if *slot == 0 => *slot = 2,
            Some(_) => {}
            None => evidence_absent = true,
        };
        for witness in &tables.witnesses {
            for id in [
                witness.edge.detail,
                witness.occurrence,
                witness.argument,
                witness.import_kind,
                witness.provenance.source_digest,
                witness.provenance.derivation_version,
            ] {
                note_evidence(id);
            }
        }
        for site in &tables.unresolved {
            for id in [
                site.occurrence,
                site.argument,
                site.receiver_type,
                site.callee,
                site.reason,
                site.provenance.source_digest,
                site.provenance.derivation_version,
            ] {
                note_evidence(id);
            }
        }

        let mut record_count = usize::from(record_absent);
        let mut evidence_count = usize::from(evidence_absent);
        for &flag in &mark {
            if flag == 1 {
                record_count += 1;
            } else if flag == 2 {
                evidence_count += 1;
            }
        }

        let mut record_pairs = Vec::<(&'t str, u32)>::with_capacity(record_count);
        let mut evidence_pairs = Vec::<(&'t str, u32)>::with_capacity(evidence_count);
        for (old_id, &flag) in mark.iter().enumerate() {
            if flag == 1 {
                record_pairs.push((
                    tables.str(octocode_engine::num::saturating_u32(old_id)),
                    octocode_engine::num::saturating_u32(old_id),
                ));
            } else if flag == 2 {
                evidence_pairs.push((
                    tables.str(octocode_engine::num::saturating_u32(old_id)),
                    octocode_engine::num::saturating_u32(old_id),
                ));
            }
        }
        if record_absent {
            record_pairs.push(("", NONE));
        }
        if evidence_absent {
            evidence_pairs.push(("", NONE));
        }

        record_pairs.sort_unstable_by(|a, b| a.0.cmp(b.0));
        evidence_pairs.sort_unstable_by(|a, b| a.0.cmp(b.0));

        // String ids are `u32` columns; the preflight refuses a dictionary
        // past them before any id is written.
        let mut texts = Vec::<&'t str>::with_capacity(record_pairs.len() + evidence_pairs.len());
        let mut sids = vec![0u32; string_count];
        let mut last_rec: Option<(&'t str, u32)> = None;
        for (text, old_id) in record_pairs {
            let new_id = if let Some((prev, prev_id)) = last_rec
                && prev == text
            {
                prev_id
            } else {
                let id = octocode_engine::num::saturating_u32(texts.len());
                texts.push(text);
                last_rec = Some((text, id));
                id
            };
            if old_id != NONE {
                sids[old_id as usize] = new_id;
            }
        }
        let records = texts.len();

        // Linear two-pointer merge against sorted `STRS` deduplicates evidence
        // strings that collide with record strings (e.g. after redaction)
        // without hashing or binary searches.
        let mut rec_i = 0usize;
        let mut last_ev: Option<(&'t str, u32)> = None;
        for (text, old_id) in evidence_pairs {
            while rec_i < records && texts[rec_i] < text {
                rec_i += 1;
            }
            let new_id = if rec_i < records && texts[rec_i] == text {
                octocode_engine::num::saturating_u32(rec_i)
            } else if let Some((prev, prev_id)) = last_ev
                && prev == text
            {
                prev_id
            } else {
                let id = octocode_engine::num::saturating_u32(texts.len());
                texts.push(text);
                last_ev = Some((text, id));
                id
            };
            if old_id != NONE {
                sids[old_id as usize] = new_id;
            }
        }

        let empty = texts[..records]
            .binary_search(&"")
            .or_else(|_| {
                texts[records..]
                    .binary_search(&"")
                    .map(|index| records + index)
            })
            .map_or(0, octocode_engine::num::saturating_u32);
        Self {
            tables,
            texts,
            records,
            sids,
            empty,
        }
    }

    /// Builds the decoded topology [`GraphTables`] (matching
    /// `SnapshotReader::topology_tables`) directly from the in-memory encoder
    /// so `graphBuild` can pre-populate `SnapshotReads` with zero disk decode.
    pub(super) fn topology_tables(&self) -> GraphTables {
        let t = self.tables;
        GraphTables {
            sources: sources::SourceTable::default(),
            strings: Strings::from_packed(&self.texts[..self.records]),
            nodes: t
                .nodes
                .iter()
                .map(|node| NodeRec {
                    key: self.sid(node.key),
                    name: self.sid(node.name),
                    detail: self.sid(node.detail),
                    ..*node
                })
                .collect(),
            edges: t
                .edges
                .iter()
                .map(|edge| EdgeRec {
                    detail: self.sid(edge.detail),
                    ..*edge
                })
                .collect(),
            witnesses: Vec::new(),
            unresolved: Vec::new(),
            declarations: Vec::new(),
            out_offsets: t.out_offsets.clone(),
            in_offsets: t.in_offsets.clone(),
            in_edges: t.in_edges.clone(),
            key_index: t.key_index.clone(),
            name_index: t.name_index.clone(),
            diagnostics: t
                .diagnostics
                .iter()
                .map(|diag| DiagRec {
                    file: self.sid(diag.file),
                    line: diag.line,
                    code: self.sid(diag.code),
                    message: self.sid(diag.message),
                    target: diag.target,
                    import_kind: if diag.import_kind == NONE {
                        NONE
                    } else {
                        self.sid(diag.import_kind)
                    },
                })
                .collect(),
            digests: t
                .digests
                .iter()
                .map(|&(node, digest)| (node, self.sid(digest)))
                .collect(),
            stamps: t.stamps.clone(),
            components: t
                .components
                .iter()
                .map(|&(node, dir, name, meta)| {
                    (node, self.sid(dir), self.sid(name), self.sid(meta))
                })
                .collect(),
            entries: t
                .entries
                .iter()
                .map(|&(node, rule)| (node, self.sid(rule)))
                .collect(),
            redacted: RedactedRows::default(),
        }
    }

    pub(super) fn sid(&self, old: u32) -> u32 {
        self.sids.get(old as usize).copied().unwrap_or(self.empty)
    }

    /// `STRS`: the record strings.
    pub(super) fn record_strings(&self) -> Vec<u8> {
        front_coded(&self.texts[..self.records])
    }

    /// `STRE`: strings only witnesses and unresolved sites reference.
    pub(super) fn evidence_texts(&self) -> &[&'t str] {
        &self.texts[self.records..]
    }

    pub(super) fn nodes(&self) -> Vec<u8> {
        let tables = self.tables;
        let mut nodes = Vec::with_capacity(tables.nodes.len().saturating_mul(20).saturating_add(5));
        put(&mut nodes, tables.nodes.len() as u64);
        for node in &tables.nodes {
            nodes.push(node.kind as u8);
            put(&mut nodes, u64::from(node.flags));
            put(&mut nodes, u64::from(self.sid(node.key)));
            put(&mut nodes, u64::from(self.sid(node.name)));
            put(&mut nodes, u64::from(self.sid(node.detail)));
            put_opt(&mut nodes, node.file);
            put_opt(&mut nodes, node.parent);
            put_opt(&mut nodes, node.line);
            if node.line == NONE || node.end_line == NONE {
                put_opt(&mut nodes, node.end_line);
            } else {
                put(
                    &mut nodes,
                    zigzag(i64::from(node.end_line) - i64::from(node.line)) + 1,
                );
            }
        }
        nodes
    }

    pub(super) fn edges(&self) -> Vec<u8> {
        let mut edges =
            Vec::with_capacity(self.tables.edges.len().saturating_mul(10).saturating_add(5));
        put(&mut edges, self.tables.edges.len() as u64);
        let mut last_src = 0u32;
        for edge in &self.tables.edges {
            put(&mut edges, u64::from(edge.src.saturating_sub(last_src)));
            last_src = edge.src;
            put(
                &mut edges,
                zigzag(i64::from(edge.dst) - i64::from(edge.src)),
            );
            let test = if edge.test { EDGE_TEST } else { 0 };
            edges.push(((edge.kind as u8) << 2) | edge.confidence as u8 | test);
            put(&mut edges, u64::from(self.sid(edge.detail)));
            put_opt(&mut edges, edge.line);
        }
        edges
    }

    pub(super) fn diagnostics(&self) -> Vec<u8> {
        let mut diags = Vec::with_capacity(
            self.tables
                .diagnostics
                .len()
                .saturating_mul(16)
                .saturating_add(5),
        );
        put(&mut diags, self.tables.diagnostics.len() as u64);
        for diag in &self.tables.diagnostics {
            put(&mut diags, u64::from(self.sid(diag.file)));
            put_opt(&mut diags, diag.line);
            put(&mut diags, u64::from(self.sid(diag.code)));
            put(&mut diags, u64::from(self.sid(diag.message)));
            put_opt(&mut diags, diag.target);
            put_opt(
                &mut diags,
                if diag.import_kind == NONE {
                    NONE
                } else {
                    self.sid(diag.import_kind)
                },
            );
        }
        diags
    }
}

pub(super) fn shared_prefix(left: &[u8], right: &[u8]) -> usize {
    left.iter().zip(right).take_while(|(a, b)| a == b).count()
}

/// Sorted strings, front-coded: shared prefix length, suffix length, suffix.
fn front_coded(texts: &[&str]) -> Vec<u8> {
    let total_len: usize = texts.iter().map(|text| text.len()).sum();
    let capacity = (total_len / 2)
        .saturating_add(texts.len().saturating_mul(4))
        .saturating_add(5);
    let mut strs = Vec::with_capacity(capacity);
    put(&mut strs, texts.len() as u64);
    let mut previous: &[u8] = &[];
    for text in texts {
        let bytes = text.as_bytes();
        let shared = shared_prefix(previous, bytes);
        put(&mut strs, shared as u64);
        put(&mut strs, (bytes.len() - shared) as u64);
        strs.extend(&bytes[shared..]);
        previous = bytes;
    }
    strs
}

/// Header, section table and 8-byte-aligned section bodies; returns the
/// file bytes and the hex body digest.
#[cfg(test)]
pub(super) fn assemble(sections: Vec<Section>) -> (Vec<u8>, String) {
    let sections = sections
        .into_iter()
        .map(|mut section| {
            if blocks::blocked(&section.tag) {
                section.bytes =
                    blocks::pack(&section.tag, &section.bytes).expect("fixture record blocks");
            } else if blocks::sealed(&section.tag) {
                section.bytes =
                    blocks::seal(&section.tag, &section.bytes, LIMITS.snapshot_bytes as u64)
                        .expect("fixture seal");
            }
            section
        })
        .collect::<Vec<_>>();
    let count = sections.len();
    let start = (HEADER_LEN + count * TABLE_ENTRY_LEN).next_multiple_of(8);
    let mut out = vec![0; start];
    let mut directory = Vec::new();
    for section in sections {
        directory.extend(section.tag);
        directory.extend((out.len() as u64).to_le_bytes());
        directory.extend((section.bytes.len() as u64).to_le_bytes());
        directory.extend(blocks::digest(&section.tag, &section.bytes).unwrap());
        out.extend(section.bytes);
        out.resize(out.len().next_multiple_of(8), 0);
    }
    let digest = octocode_engine::digest::sha256_digest(&directory);
    out[..8].copy_from_slice(MAGIC);
    out[8..12].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
    out[12..16].copy_from_slice(&(count as u32).to_le_bytes());
    out[16..HEADER_LEN].copy_from_slice(&digest);
    out[HEADER_LEN..HEADER_LEN + directory.len()].copy_from_slice(&directory);
    (out, hex::encode(digest))
}

pub(super) fn checked_encoder<'a>(
    tables: &'a GraphTables,
    limits: &Limits,
    cancel: &dyn CancellationCheck,
) -> Result<Encoder<'a>, ToolError> {
    cancel.check().map_err(ToolError::cancelled)?;
    let encoder = Encoder::new(tables);
    tables
        .sources
        .validate_with_cancel(cancel)
        .map_err(ToolError::source)?;
    tables
        .sources
        .validate_records(tables, cancel)
        .map_err(|error| {
            cancel.check().map_or_else(ToolError::cancelled, |()| {
                ToolError::new(octocode_contract_types::ErrorCode::ExecutionFailed, error)
            })
        })?;
    limits::validate(&encoder, limits).map_err(|error| {
        ToolError::new(octocode_contract_types::ErrorCode::ScopeTooBroad, error)
    })?;
    Ok(encoder)
}
