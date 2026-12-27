//! Stream a staged snapshot one section at a time.
use super::*;
/// Writes sections one at a time within `limits`; publication owns the
/// staged path and final rename. When `build_topology` is true, also returns
/// the remapped topology [`GraphTables`] so the publisher can pre-populate
/// `SnapshotReads` without re-decoding `graph.bin` on the first post-build query.
pub(crate) fn write_for_publish(
    tables: &GraphTables,
    path: &std::path::Path,
    limits: &Limits,
    cancel: &dyn CancellationCheck,
    build_topology: bool,
) -> Result<(usize, String, Option<GraphTables>), ToolError> {
    let encoder = checked_encoder(tables, limits, cancel)?;
    let mut file = octocode_io::atomic::create_new(path, 0o600).map_err(io_error)?;
    let (written, digest) = write_snapshot(&encoder, &mut file, limits, cancel)?;
    crate::ast_graph::durable::sync_file(&file, path).map_err(io_error)?;
    let topology = build_topology.then(|| encoder.topology_tables());
    Ok((written, digest, topology))
}

fn io_error(error: std::io::Error) -> ToolError {
    ToolError::new(
        octocode_contract_types::ErrorCode::FileAccessFailed,
        format!("cannot write graph snapshot: {error}"),
    )
}

pub(super) fn write_snapshot(
    encoder: &Encoder<'_>,
    output: &mut (impl std::io::Write + std::io::Seek),
    limits: &Limits,
    cancel: &dyn CancellationCheck,
) -> Result<(usize, String), ToolError> {
    let limit = limits.snapshot_bytes as u64;
    use std::io::SeekFrom;
    let t = encoder.tables;
    let mut tags = vec![
        *b"STRS", *b"STRE", *b"NODE", *b"LOOK", *b"EDGE", *b"KEYX", *b"NAMX", *b"DIAG", *b"WITN",
        *b"UNRS", *b"SRCE", *b"SRCO", *b"DECL", *b"FDIG", *b"FCMP", *b"ENTR",
    ];
    // The two source sections are encoded together, when the first is written.
    let mut origins = None;
    if !t.stamps.is_empty() {
        tags.push(*b"FSTM");
    }
    let start = (HEADER_LEN + tags.len() * TABLE_ENTRY_LEN).next_multiple_of(8);
    let mut offset = write_section(output, 0, &vec![0; start], limit, cancel)?;
    let mut directory = Vec::with_capacity(tags.len() * TABLE_ENTRY_LEN);
    let mut varint_buf = Vec::new();
    for tag in &tags {
        cancel.check().map_err(ToolError::cancelled)?;
        if tag == b"STRE" {
            let texts = encoder.evidence_texts();
            let mut section = BlockedSection::begin(output, offset, texts.len(), limit, cancel)?;
            blocks::string_blocks(texts, &mut |body| section.sealed(tag, body))?;
            offset = section.finish(tag, &mut directory)?;
            continue;
        }
        if tag == b"WITN" {
            // The two evidence sections, adjacent in the file, deflate at
            // once: WITN here, UNRS on a scoped thread. Each is the same
            // sealed body a lone pass writes.
            let (witnesses, unresolved) = std::thread::scope(|scope| {
                let unresolved =
                    scope.spawn(|| blocks::seal(b"UNRS", &encoder.unresolved(), limit));
                (
                    blocks::seal(b"WITN", &encoder.witnesses(), limit),
                    unresolved.join(),
                )
            });
            let unresolved = unresolved.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
            for (tag, body) in [(*b"WITN", witnesses?), (*b"UNRS", unresolved)] {
                cancel.check().map_err(ToolError::cancelled)?;
                directory.extend(tag);
                directory.extend(offset.to_le_bytes());
                directory.extend((body.len() as u64).to_le_bytes());
                directory.extend(blocks::digest(&tag, &body).map_err(invalid_graph)?);
                offset = write_section(output, offset, &body, limit, cancel)?;
            }
            continue;
        }
        if tag == b"UNRS" {
            // Written with WITN.
            continue;
        }
        let owned_flat: Vec<u8>;
        let flat: &[u8] = match tag {
            b"FDIG" => {
                encode_varints_into(
                    &mut varint_buf,
                    t.digests.len().saturating_mul(2),
                    t.digests
                        .iter()
                        .flat_map(|(node, digest)| [*node, encoder.sid(*digest)]),
                );
                &varint_buf
            }
            b"FCMP" => {
                encode_varints_into(
                    &mut varint_buf,
                    t.components.len().saturating_mul(4),
                    t.components.iter().flat_map(|(node, dir, name, meta)| {
                        [
                            *node,
                            encoder.sid(*dir),
                            encoder.sid(*name),
                            encoder.sid(*meta),
                        ]
                    }),
                );
                &varint_buf
            }
            b"ENTR" => {
                encode_varints_into(
                    &mut varint_buf,
                    t.entries.len().saturating_mul(2),
                    t.entries
                        .iter()
                        .flat_map(|(node, rule)| [*node, encoder.sid(*rule)]),
                );
                &varint_buf
            }
            _ => {
                owned_flat = match tag {
                    b"STRS" => encoder.record_strings(),
                    b"NODE" => encoder.nodes(),
                    b"LOOK" => {
                        super::super::selective::encode_lookup(encoder).map_err(invalid_graph)?
                    }
                    b"EDGE" => encoder.edges(),
                    b"KEYX" => varints(&t.key_index),
                    b"NAMX" => varints(&t.name_index),
                    b"DIAG" => encoder.diagnostics(),
                    b"DECL" => encoder.declarations(),
                    b"SRCE" => {
                        let (catalog, pool) =
                            sources::encode_parts(&t.sources, cancel).map_err(ToolError::source)?;
                        origins = Some(pool);
                        catalog
                    }
                    b"SRCO" => origins.take().unwrap_or_default(),
                    b"FSTM" => stamp_section(&t.stamps),
                    _ => return Err(invalid_graph("unknown encoder section".into())),
                };
                &owned_flat
            }
        };
        if blocks::blocked(tag) {
            let rows = Reader::new(flat, "encoder records")
                .rows()
                .map_err(invalid_graph)?;
            let mut section = BlockedSection::begin(output, offset, rows, limit, cancel)?;
            blocks::record_blocks(tag, flat, &mut |body| section.sealed(tag, body))?;
            offset = section.finish(tag, &mut directory)?;
            continue;
        }
        let sealed_flat;
        let flat: &[u8] = if blocks::sealed(tag) {
            sealed_flat = blocks::seal(tag, flat, limit)?;
            &sealed_flat
        } else {
            flat
        };
        directory.extend(tag);
        directory.extend(offset.to_le_bytes());
        directory.extend((flat.len() as u64).to_le_bytes());
        directory.extend(blocks::digest(tag, flat).map_err(invalid_graph)?);
        offset = write_section(output, offset, flat, limit, cancel)?;
    }
    let digest = octocode_engine::digest::sha256_digest(&directory);
    output.seek(SeekFrom::Start(0)).map_err(io_error)?;
    output.write_all(MAGIC).map_err(io_error)?;
    output
        .write_all(&FORMAT_VERSION.to_le_bytes())
        .map_err(io_error)?;
    let sections = u32::try_from(tags.len())
        .map_err(|_| invalid_graph("graph section count overflows its u32 header".into()))?;
    output
        .write_all(&sections.to_le_bytes())
        .map_err(io_error)?;
    output.write_all(&digest).map_err(io_error)?;
    output.write_all(&directory).map_err(io_error)?;
    let written = usize::try_from(offset)
        .map_err(|_| invalid_graph("graph snapshot size overflows this platform".into()))?;
    Ok((written, hex::encode(digest)))
}

/// Bounded raw-block batching before parallel DEFLATE sealing so huge snapshots
/// parallelize block compression without holding unbounded uncompressed bytes.
const SEAL_WAVE_BLOCKS: usize = 64;
const SEAL_WAVE_BYTES: usize = 16 * 1024 * 1024;

/// One blocked section on its way to the file: unsealed blocks reach the file
/// immediately and sealed 256-row blocks deflate in bounded parallel waves,
/// written in exact block order past the directory's reserved place; the
/// directory, which commits to every body, is written last.
struct BlockedSection<'o, O> {
    output: &'o mut O,
    start: u64,
    end: u64,
    limit: u64,
    directory: Vec<u8>,
    pending: Vec<blocks::PendingBlock>,
    pending_bytes: usize,
    cancel: &'o dyn CancellationCheck,
}

impl<'o, O: std::io::Write + std::io::Seek> BlockedSection<'o, O> {
    fn begin(
        output: &'o mut O,
        start: u64,
        rows: usize,
        limit: u64,
        cancel: &'o dyn CancellationCheck,
    ) -> Result<Self, ToolError> {
        let directory = blocks::directory_start(rows)?;
        let length = blocks::PREFIX + rows.div_ceil(blocks::ROWS) * blocks::ENTRY;
        checked_end(start, length, limit)?;
        let end = start + length as u64;
        output
            .seek(std::io::SeekFrom::Start(end))
            .map_err(io_error)?;
        Ok(Self {
            output,
            start,
            end,
            limit,
            directory,
            pending: Vec::new(),
            pending_bytes: 0,
            cancel,
        })
    }

    fn body(&mut self, body: &blocks::Body<'_>) -> Result<(), ToolError> {
        let end = self
            .end
            .checked_add(body.bytes.len() as u64)
            .filter(|end| *end <= self.limit)
            .ok_or_else(|| over_limit(self.limit))?;
        blocks::directory_entry(&mut self.directory, body, self.end - self.start);
        write_chunks(self.output, body.bytes, self.cancel)?;
        self.end = end;
        Ok(())
    }

    fn sealed_block(&mut self, block: &blocks::SealedBlock) -> Result<(), ToolError> {
        let end = self
            .end
            .checked_add(block.bytes.len() as u64)
            .filter(|end| *end <= self.limit)
            .ok_or_else(|| over_limit(self.limit))?;
        blocks::directory_entry_prehashed(
            &mut self.directory,
            (block.first, block.last, block.count),
            self.end - self.start,
            block.bytes.len() as u64,
            &block.digest,
        );
        write_chunks(self.output, &block.bytes, self.cancel)?;
        self.end = end;
        Ok(())
    }

    fn flush_pending(&mut self, tag: &[u8; 4]) -> Result<(), ToolError> {
        if self.pending.is_empty() {
            return Ok(());
        }
        self.pending_bytes = 0;
        let pending = std::mem::take(&mut self.pending);
        for block in blocks::seal_blocks(tag, pending, self.limit, self.cancel)? {
            self.sealed_block(&block)?;
        }
        Ok(())
    }

    /// [`Self::body`] of the stored form of `body`, a block of `tag`.
    fn sealed(&mut self, tag: &[u8; 4], body: blocks::Body<'_>) -> Result<(), ToolError> {
        if !blocks::sealed(tag) {
            return self.body(&body);
        }
        blocks::check_raw_limit(body.bytes.len(), self.limit)?;
        self.pending_bytes = self.pending_bytes.saturating_add(body.bytes.len());
        self.pending.push(blocks::PendingBlock {
            first: body.first,
            last: body.last,
            count: body.count,
            raw: body.bytes.to_vec(),
        });
        if self.pending.len() >= SEAL_WAVE_BLOCKS || self.pending_bytes >= SEAL_WAVE_BYTES {
            self.flush_pending(tag)?;
        }
        Ok(())
    }

    /// Writes the directory and the padding, adds the section to the outer
    /// `table`, and returns where the next section starts.
    fn finish(mut self, tag: &[u8; 4], table: &mut Vec<u8>) -> Result<u64, ToolError> {
        use std::io::SeekFrom;
        self.flush_pending(tag)?;
        let length = usize::try_from(self.end - self.start)
            .map_err(|_| invalid_graph("graph section size overflows this platform".into()))?;
        let (next, padding) = checked_end(self.start, length, self.limit)?;
        self.output
            .seek(SeekFrom::Start(self.start))
            .map_err(io_error)?;
        self.output.write_all(&self.directory).map_err(io_error)?;
        self.output
            .seek(SeekFrom::Start(self.end))
            .map_err(io_error)?;
        self.output
            .write_all(&[0; 8][..padding])
            .map_err(io_error)?;
        table.extend(tag);
        table.extend(self.start.to_le_bytes());
        table.extend((length as u64).to_le_bytes());
        table.extend(octocode_engine::digest::sha256_digest(&self.directory));
        Ok(next)
    }
}

fn write_chunks(
    output: &mut impl std::io::Write,
    bytes: &[u8],
    cancel: &dyn CancellationCheck,
) -> Result<(), ToolError> {
    for chunk in bytes.chunks(64 * 1024) {
        cancel.check().map_err(ToolError::cancelled)?;
        output.write_all(chunk).map_err(io_error)?;
    }
    Ok(())
}

fn write_section(
    output: &mut impl std::io::Write,
    offset: u64,
    bytes: &[u8],
    limit: u64,
    cancel: &dyn CancellationCheck,
) -> Result<u64, ToolError> {
    let (end, padding) = checked_end(offset, bytes.len(), limit)?;
    write_chunks(output, bytes, cancel)?;
    output.write_all(&[0; 8][..padding]).map_err(io_error)?;
    Ok(end)
}

/// The end of a `length`-byte section at `offset`, padded, within `limit`.
fn checked_end(offset: u64, length: usize, limit: u64) -> Result<(u64, usize), ToolError> {
    let padding = (8 - length % 8) % 8;
    let end = u64::try_from(length)
        .ok()
        .and_then(|length| offset.checked_add(length))
        .and_then(|end| end.checked_add(padding as u64))
        .filter(|end| *end <= limit)
        .ok_or_else(|| over_limit(limit))?;
    Ok((end, padding))
}

fn over_limit(limit: u64) -> ToolError {
    ToolError::new(
        octocode_contract_types::ErrorCode::ScopeTooBroad,
        format!("encoded graph exceeds the {limit}-byte snapshot limit; ingest a narrower scope"),
    )
}

fn invalid_graph(message: String) -> ToolError {
    ToolError::new(octocode_contract_types::ErrorCode::Decode, message)
}

fn encode_varints_into(out: &mut Vec<u8>, count: usize, values: impl IntoIterator<Item = u32>) {
    out.clear();
    out.reserve(count.saturating_mul(3).saturating_add(5));
    put(out, count as u64);
    for value in values {
        put(out, u64::from(value));
    }
}

#[cfg(test)]
mod tests;
