use super::*;
use budget::{Budget, Input, invalid};
use octocode_engine::text::analysis::SourceCatalog;
mod codec;
mod packed;
mod parallel;
pub(crate) use packed::PackedOrigins;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct OriginIndex {
    pub offset: u32,
    pub unit: u32,
    pub range: ByteRange,
    pub bytes: u32,
    pub items: u32,
}
const _: () = assert!(
    std::mem::size_of::<OriginIndex>() == super::super::super::super::limits::ORIGIN_INDEX_BYTES
);
#[derive(Debug, Default, Eq, PartialEq)]
pub(super) struct OriginPool {
    encoded: Vec<u8>,
    index: Vec<OriginIndex>,
    /// A sparse pool of `origins` entries holds only the blocks read so far,
    /// keyed by first reference, with offsets local to each block's records.
    sparse: Option<Sparse>,
}

#[derive(Debug, Default, Eq, PartialEq)]
struct Sparse {
    origins: usize,
    blocks: std::collections::BTreeMap<u32, std::sync::Arc<OriginBlock>>,
}

/// One authenticated `SRCO` block, its entries checked structurally: every
/// reader of the snapshot may share it.
#[derive(Debug, Eq, PartialEq)]
pub(in super::super) struct OriginBlock {
    entries: Vec<OriginIndex>,
    records: Vec<u8>,
}

impl OriginBlock {
    /// The bytes it holds.
    pub(in super::super) fn weight(&self) -> usize {
        std::mem::size_of::<Self>()
            .saturating_add(
                self.entries
                    .len()
                    .saturating_mul(std::mem::size_of::<OriginIndex>()),
            )
            .saturating_add(self.records.len())
    }
}
impl OriginPool {
    #[cfg(test)]
    pub(super) fn storage_bytes(&self) -> (usize, usize) {
        (
            self.encoded.len(),
            self.index.len() * std::mem::size_of::<OriginIndex>(),
        )
    }
    #[cfg(test)]
    pub(super) fn entries_mut(&mut self) -> &mut [OriginIndex] {
        &mut self.index
    }

    pub(super) fn sparse(origins: usize) -> Self {
        Self {
            sparse: Some(Sparse {
                origins,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// Whether `reference` is readable now: always for a whole pool.
    pub(super) fn has(&self, reference: u32) -> bool {
        self.sparse
            .as_ref()
            .is_none_or(|sparse| Self::block_of(sparse, reference).is_some())
    }

    fn block_of(sparse: &Sparse, reference: u32) -> Option<(&[OriginIndex], &[u8], usize)> {
        let (first, block) = sparse.blocks.range(..=reference).next_back()?;
        let at = (reference - first) as usize;
        (at < block.entries.len()).then_some((
            block.entries.as_slice(),
            block.records.as_slice(),
            at,
        ))
    }

    /// One `SRCO` block body of `count` origins starting at `first`: its
    /// entries checked structurally (each record is decoded and validated
    /// when read), then exactly their records.
    pub(super) fn read_block(
        &self,
        first: u32,
        count: u32,
        body: &[u8],
        descriptors: &SourceDescriptors,
        cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    ) -> Result<OriginBlock, SourceError> {
        let origins = self.sparse.as_ref().map_or(0, |sparse| sparse.origins);
        if first as usize + count as usize > origins {
            return Err(invalid("graph source origin block exceeds the pool"));
        }
        let mut budget = Budget::new(cancel, &LIMITS);
        let mut input = Input::new(body, &mut budget);
        let (entries, length) = read_entries(&mut input, count as usize, descriptors)?;
        let records = input
            .reader
            .take(length as usize)
            .map_err(|_| invalid("truncated source origin records"))?
            .to_vec();
        input.finish()?;
        Ok(OriginBlock { entries, records })
    }

    /// Admits a block [`Self::read_block`] returned for origins from `first`.
    pub(super) fn insert_block(&mut self, first: u32, block: std::sync::Arc<OriginBlock>) {
        if let Some(sparse) = &mut self.sparse {
            sparse.blocks.insert(first, block);
        }
    }

    pub(super) fn get(&self, reference: u32) -> Result<&OriginIndex, SourceError> {
        let entry = match &self.sparse {
            Some(sparse) => Self::block_of(sparse, reference).map(|(entries, _, at)| &entries[at]),
            None => self.index.get(reference as usize),
        };
        entry.ok_or_else(|| invalid("graph source origin reference is out of bounds"))
    }
    /// The decoded record and the unit index it names, unvalidated; readers
    /// use [`Self::checked_origin`].
    fn record(
        &self,
        reference: u32,
        descriptors: &SourceDescriptors,
        budget: &mut Budget<'_>,
    ) -> Result<(u32, OriginProjection), SourceError> {
        let (index, encoded, at): (&[OriginIndex], &[u8], usize) = match &self.sparse {
            Some(sparse) => Self::block_of(sparse, reference)
                .ok_or_else(|| invalid("graph source origin reference is out of bounds"))?,
            None => (&self.index, &self.encoded, reference as usize),
        };
        let entry = index
            .get(at)
            .ok_or_else(|| invalid("graph source origin reference is out of bounds"))?;
        let end = index
            .get(at + 1)
            .map_or(encoded.len(), |next| next.offset as usize);
        let bytes = encoded
            .get(entry.offset as usize..end)
            .ok_or_else(|| invalid("invalid source origin byte index"))?;
        let mut input = Input::new(bytes, budget);
        let record = codec::read(&mut input, descriptors)?;
        input.finish()?;
        Ok(record)
    }
    /// Every record admitted: the persisted index, then each origin decoded
    /// and validated against the catalog and its entry.
    pub(super) fn read(
        input: &mut Input<'_, '_, '_>,
        descriptors: &SourceDescriptors,
    ) -> Result<Self, SourceError> {
        let pool = Self::read_index(input, descriptors)?;
        pool.validate(descriptors, input.budget)?;
        Ok(pool)
    }
    /// The persisted index and the encoded records, without decoding them.
    /// Entries are checked structurally: record extents partition the
    /// records and every unit exists. [`Self::checked_origin`] decodes and
    /// validates a record when it is read.
    pub(super) fn read_index(
        input: &mut Input<'_, '_, '_>,
        descriptors: &SourceDescriptors,
    ) -> Result<Self, SourceError> {
        let count = input.count()?;
        // Admitted a block at a time, as a reader admits the blocks it reads:
        // each block's entries and records on their own charge.
        let mut index = Vec::new();
        let mut offset = 0u32;
        let mut left = count;
        while left > 0 {
            let rows = left.min(parallel::BLOCK);
            let mut admission = input.budget.scratch();
            let mut block = Input {
                reader: Reader {
                    bytes: input.reader.bytes,
                    at: input.reader.at,
                    what: input.reader.what,
                },
                budget: &mut admission,
            };
            let (entries, length) = read_entries(&mut block, rows, descriptors)?;
            input.reader.at = block.reader.at;
            index.extend(entries.into_iter().map(|entry| OriginIndex {
                offset: entry.offset + offset,
                ..entry
            }));
            offset = offset
                .checked_add(length)
                .ok_or_else(|| invalid("source origin index overflows u32"))?;
            left -= rows;
        }
        let records = input
            .reader
            .take(offset as usize)
            .map_err(|_| invalid("truncated source origin records"))?;
        let encoded = records.to_vec();
        input.finish()?;
        Ok(Self {
            encoded,
            index,
            sparse: None,
        })
    }
    /// Index entries (record length, unit, range, decode charge), then the
    /// encoded records.
    /// The output is the writer's own memory: values are checked against
    /// their `u32` columns, never charged as a reader's admission.
    pub(super) fn write(
        &self,
        out: &mut Vec<u8>,
        budget: &mut Budget<'_>,
    ) -> Result<(), SourceError> {
        let put = |out: &mut Vec<u8>, value: usize| -> Result<(), SourceError> {
            budget.check()?;
            writer::put(out, u64::from(narrow(value)?));
            Ok(())
        };
        put(out, self.index.len())?;
        for (reference, entry) in self.index.iter().enumerate() {
            let end = self
                .index
                .get(reference + 1)
                .map_or(self.encoded.len(), |next| next.offset as usize);
            for value in [
                end - entry.offset as usize,
                entry.unit as usize,
                entry.range.start_byte as usize,
                entry.range.end_byte as usize,
                entry.bytes as usize,
                entry.items as usize,
            ] {
                put(out, value)?;
            }
        }
        out.extend_from_slice(&self.encoded);
        Ok(())
    }
    /// What a reader admits: each block on its own ([`admit_block`]).
    pub(super) fn admit_read(&self, budget: &mut Budget<'_>) -> Result<(), SourceError> {
        for block in self.index.chunks(parallel::BLOCK) {
            admit_block(&mut budget.scratch(), block)?;
        }
        Ok(())
    }
    /// One origin, decoded and validated against `catalog` and its index entry.
    pub(super) fn checked_origin(
        &self,
        reference: u32,
        descriptors: &SourceDescriptors,
        catalog: &SourceCatalog<'_>,
        map: &mut octocode_engine::text::analysis::MapBudget<'_>,
        budget: &mut Budget<'_>,
    ) -> Result<OriginProjection, SourceError> {
        let entry = *self.get(reference)?;
        let before = (budget.bytes, budget.items);
        let (unit, origin) = self.record(reference, descriptors, budget)?;
        let range = super::range(&origin);
        if entry.range != range
            || entry.unit != unit
            || entry.bytes as usize != budget.bytes - before.0
            || entry.items as usize != budget.items - before.1
        {
            return Err(invalid(
                "source origin index disagrees with encoded evidence",
            ));
        }
        catalog.validate_projection(&origin, range, map)?;
        Ok(origin)
    }
}
/// `count` index entries with offsets from the first record; returns them
/// and their records' total length. Each length is nonzero and each unit
/// exists.
fn read_entries(
    input: &mut Input<'_, '_, '_>,
    count: usize,
    descriptors: &SourceDescriptors,
) -> Result<(Vec<OriginIndex>, u32), SourceError> {
    let mut index = input.budget.vector(count)?;
    let mut offset = 0u32;
    for _ in 0..count {
        let length = input.number()?;
        let entry = OriginIndex {
            offset,
            unit: input.number()?,
            range: input.range()?,
            bytes: input.number()?,
            items: input.number()?,
        };
        if length == 0 || entry.unit as usize >= descriptors.units.len() {
            return Err(invalid(
                "source origin index disagrees with encoded evidence",
            ));
        }
        offset = offset
            .checked_add(length)
            .ok_or_else(|| invalid("source origin index overflows u32"))?;
        index.push(entry);
    }
    Ok((index, offset))
}

/// What admitting one block of origins charges: its index entries, then
/// every origin's decode. The writer, the publication preflight and every
/// reader charge a block exactly this, each block on its own budget.
pub(super) fn admit_block(
    admission: &mut Budget<'_>,
    entries: &[OriginIndex],
) -> Result<(), SourceError> {
    admission.vector_cost::<OriginIndex>(entries.len())?;
    for entry in entries {
        admission.charge(entry.bytes as usize, entry.items as usize)?;
    }
    Ok(())
}

fn narrow(value: usize) -> Result<u32, SourceError> {
    u32::try_from(value).map_err(|_| invalid("source origin index overflows u32"))
}
