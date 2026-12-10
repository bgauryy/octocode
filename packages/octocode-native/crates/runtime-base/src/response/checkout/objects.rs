//! A file's entry in a commit, read from the repository's own object store
//! (loose objects and version-2 pack indexes, deltas resolved), never by
//! running git: a repository's config can make git run commands, so a read
//! tool never starts it. Only SHA-1 repositories are read; anything this
//! reader cannot place (an alternate store, a SHA-256 repository, a corrupt
//! object) answers `None`, which the caller states as unverified.
use flate2::bufread::ZlibDecoder;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// A git object id (SHA-1).
pub(super) type ObjectId = [u8; 20];

/// The most bytes a commit or tree object is read to: far past any real
/// one, a bound on what a corrupt store can make this reader hold.
const TREE_LIMIT: usize = 64 * 1024 * 1024;

/// The most delta links resolved for one object (git packs at depth 50).
const DELTA_DEPTH: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Commit,
    Tree,
    Blob,
    Tag,
}

impl Kind {
    fn of_name(name: &[u8]) -> Option<Self> {
        match name {
            b"commit" => Some(Self::Commit),
            b"tree" => Some(Self::Tree),
            b"blob" => Some(Self::Blob),
            b"tag" => Some(Self::Tag),
            _ => None,
        }
    }

    fn of_pack_type(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Commit),
            2 => Some(Self::Tree),
            3 => Some(Self::Blob),
            4 => Some(Self::Tag),
            _ => None,
        }
    }
}

/// One repository's object directory (`<common git dir>/objects`), its
/// pack indexes listed once and each tree it reads kept, so the files of
/// one row share the trees above them.
pub(super) struct Store {
    objects: PathBuf,
    indexes: std::sync::OnceLock<Vec<PathBuf>>,
    trees: HashMap<ObjectId, Vec<u8>>,
}

/// An entry of a tree: its mode and object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) mode: u32,
    pub(super) id: ObjectId,
}

impl Store {
    pub(super) fn new(common: &Path) -> Self {
        Self {
            objects: common.join("objects"),
            indexes: std::sync::OnceLock::new(),
            trees: HashMap::new(),
        }
    }

    /// The root tree of commit `commit`; `Err` when the store cannot tell.
    pub(super) fn root_tree(&self, commit: &ObjectId) -> Result<ObjectId, ()> {
        let (kind, body) = self.object(commit, TREE_LIMIT).ok_or(())?;
        if kind != Kind::Commit {
            return Err(());
        }
        body.strip_prefix(b"tree ")
            .and_then(|rest| rest.get(..40))
            .and_then(parse_hex)
            .ok_or(())
    }

    /// The entry `path` (slash-separated, relative to the tree's top) names
    /// in the tree `root`; `Ok(None)` when the tree has no such entry, `Err`
    /// when the store cannot tell.
    pub(super) fn entry(&mut self, root: &ObjectId, path: &str) -> Result<Option<Entry>, ()> {
        let mut current = Entry {
            mode: 0o040000,
            id: *root,
        };
        for name in path.split('/').filter(|name| !name.is_empty()) {
            if current.mode != 0o040000 {
                return Ok(None);
            }
            match tree_entry(self.tree(current.id)?, name.as_bytes())? {
                Some(entry) => current = entry,
                None => return Ok(None),
            }
        }
        Ok(Some(current))
    }

    /// The body of tree `id`, read once.
    fn tree(&mut self, id: ObjectId) -> Result<&[u8], ()> {
        if !self.trees.contains_key(&id) {
            let (kind, body) = self.object(&id, TREE_LIMIT).ok_or(())?;
            if kind != Kind::Tree {
                return Err(());
            }
            self.trees.insert(id, body);
        }
        self.trees.get(&id).map(Vec::as_slice).ok_or(())
    }

    /// The object `id`, its body at most `limit` bytes; `None` when this
    /// store does not hold it, or it is larger.
    fn object(&self, id: &ObjectId, limit: usize) -> Option<(Kind, Vec<u8>)> {
        self.loose(id, limit)
            .or_else(|| self.packed(id, limit, DELTA_DEPTH))
    }

    fn loose(&self, id: &ObjectId, limit: usize) -> Option<(Kind, Vec<u8>)> {
        let hex = hex::encode(id);
        let (fan, rest) = hex.split_at(2);
        let file = File::open(self.objects.join(fan).join(rest)).ok()?;
        let mut inflated = ZlibDecoder::new(BufReader::new(file));
        let mut header = Vec::new();
        loop {
            match read_byte(&mut inflated)? {
                0 => break,
                byte if header.len() < 64 => header.push(byte),
                _ => return None,
            }
        }
        let (name, size) = header.split_at(header.iter().position(|&byte| byte == b' ')?);
        let size: usize = std::str::from_utf8(size.get(1..)?).ok()?.parse().ok()?;
        let kind = Kind::of_name(name)?;
        (size <= limit).then_some(())?;
        let body = read_exact_vec(&mut inflated, size)?;
        Some((kind, body))
    }

    /// The object `id` from the first pack whose index lists it.
    fn packed(&self, id: &ObjectId, limit: usize, depth: usize) -> Option<(Kind, Vec<u8>)> {
        let indexes = self.indexes.get_or_init(|| {
            std::fs::read_dir(self.objects.join("pack"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("idx"))
                .collect()
        });
        indexes.iter().find_map(|index| {
            let offset = index_offset(index, id)?;
            self.pack_object(&index.with_extension("pack"), offset, limit, depth)
        })
    }

    /// The object at `offset` of the pack at `pack`, deltas resolved.
    fn pack_object(
        &self,
        pack: &Path,
        offset: u64,
        limit: usize,
        depth: usize,
    ) -> Option<(Kind, Vec<u8>)> {
        let depth = depth.checked_sub(1)?;
        let mut file = File::open(pack).ok()?;
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut reader = BufReader::new(file);
        let mut byte = read_byte(&mut reader)?;
        let code = (byte >> 4) & 0b111;
        let mut size = u64::from(byte & 0x0f);
        let mut shift = 4u32;
        while byte & 0x80 != 0 {
            byte = read_byte(&mut reader)?;
            size |= u64::from(byte & 0x7f).checked_shl(shift)?;
            shift += 7;
        }
        let size = usize::try_from(size).ok()?;
        match code {
            6 => {
                let mut byte = read_byte(&mut reader)?;
                let mut back = u64::from(byte & 0x7f);
                while byte & 0x80 != 0 {
                    byte = read_byte(&mut reader)?;
                    back = (back.checked_add(1)?.checked_shl(7)?) | u64::from(byte & 0x7f);
                }
                let delta = inflate(&mut reader, size, base_limit(limit))?;
                let base_offset = offset.checked_sub(back)?;
                let (kind, base) = self.pack_object(pack, base_offset, base_limit(limit), depth)?;
                Some((kind, apply_delta(&base, &delta, limit)?))
            }
            7 => {
                let mut base_id = [0u8; 20];
                reader.read_exact(&mut base_id).ok()?;
                let delta = inflate(&mut reader, size, base_limit(limit))?;
                let (kind, base) = self
                    .loose(&base_id, base_limit(limit))
                    .or_else(|| self.packed(&base_id, base_limit(limit), depth))?;
                Some((kind, apply_delta(&base, &delta, limit)?))
            }
            code => {
                let kind = Kind::of_pack_type(code)?;
                (size <= limit).then_some(())?;
                Some((kind, inflate(&mut reader, size, limit)?))
            }
        }
    }
}

/// The most bytes a delta or its base is read to for a target of at most
/// `limit` bytes: a delta's base can be larger than its target.
fn base_limit(limit: usize) -> usize {
    limit.saturating_mul(2).max(TREE_LIMIT)
}

/// The entry named `name` in a tree object's body; `Ok(None)` when it has no
/// such entry, `Err` for a malformed tree.
fn tree_entry(body: &[u8], name: &[u8]) -> Result<Option<Entry>, ()> {
    let mut rest = body;
    while !rest.is_empty() {
        let space = rest.iter().position(|&byte| byte == b' ').ok_or(())?;
        let mode = std::str::from_utf8(rest.get(..space).ok_or(())?)
            .ok()
            .and_then(|digits| u32::from_str_radix(digits, 8).ok())
            .ok_or(())?;
        let after = rest.get(space + 1..).ok_or(())?;
        let nul = after.iter().position(|&byte| byte == 0).ok_or(())?;
        let entry_name = after.get(..nul).ok_or(())?;
        let id: ObjectId = after
            .get(nul + 1..nul + 21)
            .and_then(|id| id.try_into().ok())
            .ok_or(())?;
        if entry_name == name {
            return Ok(Some(Entry { mode, id }));
        }
        rest = after.get(nul + 21..).ok_or(())?;
    }
    Ok(None)
}

/// The offset in its pack of object `id`, from a version-2 pack index.
fn index_offset(index: &Path, id: &ObjectId) -> Option<u64> {
    let mut file = File::open(index).ok()?;
    let mut head = [0u8; 8];
    file.read_exact(&mut head).ok()?;
    if head != [0xff, b't', b'O', b'c', 0, 0, 0, 2] {
        return None;
    }
    let fanout_at = |file: &mut File, slot: u64| -> Option<u64> {
        file.seek(SeekFrom::Start(8 + 4 * slot)).ok()?;
        let mut word = [0u8; 4];
        file.read_exact(&mut word).ok()?;
        Some(u64::from(u32::from_be_bytes(word)))
    };
    let first = u64::from(*id.first()?);
    let total = fanout_at(&mut file, 255)?;
    let mut low = match first {
        0 => 0,
        _ => fanout_at(&mut file, first - 1)?,
    };
    let mut high = fanout_at(&mut file, first)?;
    let names = 8 + 256 * 4;
    let mut name = [0u8; 20];
    while low < high {
        let middle = low + (high - low) / 2;
        file.seek(SeekFrom::Start(names + middle * 20)).ok()?;
        file.read_exact(&mut name).ok()?;
        match name.cmp(id) {
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
            std::cmp::Ordering::Equal => {
                let offsets = names + total * 20 + total * 4;
                file.seek(SeekFrom::Start(offsets + middle * 4)).ok()?;
                let mut word = [0u8; 4];
                file.read_exact(&mut word).ok()?;
                let small = u32::from_be_bytes(word);
                if small & 0x8000_0000 == 0 {
                    return Some(u64::from(small));
                }
                let large = offsets + total * 4 + u64::from(small & 0x7fff_ffff) * 8;
                file.seek(SeekFrom::Start(large)).ok()?;
                let mut wide = [0u8; 8];
                file.read_exact(&mut wide).ok()?;
                return Some(u64::from_be_bytes(wide));
            }
        }
    }
    None
}

/// Apply a git delta to `base`: its target, at most `limit` bytes.
fn apply_delta(base: &[u8], delta: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut at = 0usize;
    let varint = |at: &mut usize| -> Option<usize> {
        let mut value = 0usize;
        let mut shift = 0u32;
        loop {
            let byte = *delta.get(*at)?;
            *at += 1;
            value |= usize::from(byte & 0x7f).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(value);
            }
            shift += 7;
        }
    };
    let source = varint(&mut at)?;
    let target = varint(&mut at)?;
    if source != base.len() || target > limit {
        return None;
    }
    let mut out = Vec::with_capacity(target);
    while let Some(&op) = delta.get(at) {
        at += 1;
        if op & 0x80 != 0 {
            let mut field = |bits: u8, bytes: usize| -> Option<usize> {
                let mut value = 0usize;
                for index in 0..bytes {
                    if op & (bits << index) != 0 {
                        value |= usize::from(*delta.get(at)?) << (index * 8);
                        at += 1;
                    }
                }
                Some(value)
            };
            let offset = field(0x01, 4)?;
            let size = match field(0x10, 3)? {
                0 => 0x10000,
                size => size,
            };
            out.extend_from_slice(base.get(offset..offset.checked_add(size)?)?);
        } else if op != 0 {
            let size = usize::from(op);
            out.extend_from_slice(delta.get(at..at.checked_add(size)?)?);
            at += size;
        } else {
            return None;
        }
        if out.len() > target {
            return None;
        }
    }
    (out.len() == target).then_some(out)
}

/// The next `size` inflated bytes of the zlib stream at `reader`, when it is
/// at most `limit`.
fn inflate(reader: &mut BufReader<File>, size: usize, limit: usize) -> Option<Vec<u8>> {
    (size <= limit).then_some(())?;
    read_exact_vec(&mut ZlibDecoder::new(reader), size)
}

fn read_exact_vec(reader: &mut impl Read, size: usize) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    reader
        .take(u64::try_from(size).ok()?)
        .read_to_end(&mut body)
        .ok()?;
    (body.len() == size).then_some(body)
}

fn read_byte(reader: &mut impl Read) -> Option<u8> {
    let mut byte = [0u8; 1];
    reader.read_exact(&mut byte).ok()?;
    let [byte] = byte;
    Some(byte)
}

/// A 40-digit lowercase hex object id.
/// The object id of a blob holding `bytes`: git's SHA-1 of its header and
/// content.
pub(super) fn blob_id(bytes: &[u8]) -> ObjectId {
    use sha1::{Digest, Sha1};
    let mut digest = Sha1::new();
    digest.update(format!("blob {}\0", bytes.len()).as_bytes());
    digest.update(bytes);
    digest.finalize().into()
}

pub(super) fn parse_hex(text: &[u8]) -> Option<ObjectId> {
    let mut id = [0u8; 20];
    hex::decode_to_slice(text, &mut id).ok()?;
    Some(id)
}
