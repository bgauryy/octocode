//! Dense sorted `FileId(u32)` interning, `O(1)` `Vec<Option<V>>` file tables,
//! and bitset membership for graph construction and cycle analysis.
//!
//! Sorting discovered workspace-relative paths once at the start of graph
//! assembly assigns monotonic `FileId(0..N)` where `a < b <=> path(a) < path(b)`.
//! Every per-file pass then indexes contiguous `Vec` slots or `u64` bitset words
//! in `O(1)` while iterating in exact lexicographic path order without duplicate
//! heap `String` keys or `BTreeMap` node allocations.

use foldhash::fast::FixedState;
use serde::ser::{Serialize, SerializeMap, Serializer};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

/// Dense 0-based index into a [`FileTable`] ordered lexicographically by path.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub(crate) struct FileId(pub u32);

const _: () = assert!(std::mem::size_of::<FileId>() == 4);

impl FileId {
    #[inline]
    pub(crate) const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Immutable sorted table of workspace-relative file paths mapped to [`FileId`].
#[derive(Clone, Debug)]
pub(crate) struct FileTable {
    paths: Box<[String]>,
    index: HashMap<Box<str>, FileId, FixedState>,
}

impl Default for FileTable {
    fn default() -> Self {
        Self {
            paths: Box::new([]),
            index: HashMap::with_hasher(FixedState::default()),
        }
    }
}

fn empty_table() -> Arc<FileTable> {
    static EMPTY: LazyLock<Arc<FileTable>> = LazyLock::new(|| Arc::new(FileTable::default()));
    Arc::clone(&EMPTY)
}

impl FileTable {
    /// Interns `paths` into sorted unique `FileId(0..N)` coordinates.
    pub(crate) fn new(paths: impl IntoIterator<Item = String>) -> Self {
        let mut sorted: Vec<String> = paths.into_iter().collect();
        sorted.sort_unstable();
        sorted.dedup();
        for path in &mut sorted {
            path.shrink_to_fit();
        }
        let paths = sorted.into_boxed_slice();
        let mut index = HashMap::with_capacity_and_hasher(paths.len(), FixedState::default());
        for (at, path) in paths.iter().enumerate() {
            index.insert(
                path.as_str().into(),
                FileId(octocode_engine::num::saturating_u32(at)),
            );
        }
        Self { paths, index }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.paths.len()
    }

    #[inline]
    pub(crate) fn id(&self, path: &str) -> Option<FileId> {
        self.index.get(path).copied()
    }

    #[cfg(test)]
    pub(crate) fn contains(&self, path: &str) -> bool {
        self.index.contains_key(path)
    }

    #[cfg(test)]
    pub(crate) fn path(&self, id: FileId) -> &String {
        &self.paths[id.index()]
    }

    #[inline]
    pub(crate) fn paths(&self) -> &[String] {
        &self.paths
    }
}

/// Dense `FileId`-indexed `Vec<Option<V>>` replacing `BTreeMap<String, V>`.
#[derive(Clone, Debug)]
pub(crate) struct FileMap<V> {
    table: Arc<FileTable>,
    slots: Vec<Option<V>>,
    len: usize,
}

impl<V> Default for FileMap<V> {
    fn default() -> Self {
        Self {
            table: empty_table(),
            slots: Vec::new(),
            len: 0,
        }
    }
}

impl<V> FileMap<V> {
    /// Pre-sizes `table.len()` slots with zero map-node allocations.
    pub(crate) fn with_table(table: Arc<FileTable>) -> Self {
        let mut slots = Vec::with_capacity(table.len());
        slots.resize_with(table.len(), || None);
        Self {
            table,
            slots,
            len: 0,
        }
    }

    /// Builds a `FileMap` over `table` from `(path, value)` pairs.
    pub(crate) fn from_entries(
        table: Arc<FileTable>,
        entries: impl IntoIterator<Item = (String, V)>,
    ) -> Self {
        let mut map = Self::with_table(table);
        for (key, value) in entries {
            map.insert(key, value);
        }
        map
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(crate) fn clear(&mut self) {
        self.slots.clear();
        self.len = 0;
    }

    #[inline]
    pub(crate) fn insert_id(&mut self, id: FileId, value: V) -> Option<V> {
        let idx = id.index();
        if idx >= self.slots.len() {
            self.slots
                .resize_with(self.table.len().max(idx + 1), || None);
        }
        let prev = self.slots[idx].replace(value);
        if prev.is_none() {
            self.len += 1;
        }
        prev
    }

    pub(crate) fn insert(&mut self, key: String, value: V) -> Option<V> {
        if let Some(id) = self.table.id(&key) {
            return self.insert_id(id, value);
        }
        self.insert_uninterned(key, value)
    }

    #[cold]
    #[inline(never)]
    fn insert_uninterned(&mut self, key: String, value: V) -> Option<V> {
        let old_table = Arc::clone(&self.table);
        let old_slots = std::mem::take(&mut self.slots);
        let mut paths = Vec::with_capacity(old_table.len() + 1);
        paths.extend(old_table.paths().iter().cloned());
        paths.push(key.clone());
        let new_table = Arc::new(FileTable::new(paths));
        let mut rebuilt = Self::with_table(new_table);
        for (idx, slot) in old_slots.into_iter().enumerate() {
            if let Some(existing) = slot
                && let Some(new_id) = rebuilt.table.id(&old_table.paths()[idx])
            {
                rebuilt.insert_id(new_id, existing);
            }
        }
        let prev = rebuilt
            .table
            .id(&key)
            .and_then(|target_id| rebuilt.insert_id(target_id, value));
        *self = rebuilt;
        prev
    }

    #[inline]
    pub(crate) fn get_id(&self, id: FileId) -> Option<&V> {
        self.slots.get(id.index()).and_then(Option::as_ref)
    }

    #[inline]
    pub(crate) fn get_id_mut(&mut self, id: FileId) -> Option<&mut V> {
        self.slots.get_mut(id.index()).and_then(Option::as_mut)
    }

    #[inline]
    pub(crate) fn get<Q: AsRef<str> + ?Sized>(&self, key: &Q) -> Option<&V> {
        self.get_id(self.table.id(key.as_ref())?)
    }

    #[inline]
    pub(crate) fn get_mut<Q: AsRef<str> + ?Sized>(&mut self, key: &Q) -> Option<&mut V> {
        let id = self.table.id(key.as_ref())?;
        self.get_id_mut(id)
    }

    #[inline]
    pub(crate) fn contains_key<Q: AsRef<str> + ?Sized>(&self, key: &Q) -> bool {
        self.get(key).is_some()
    }

    #[inline]
    pub(crate) fn remove<Q: AsRef<str> + ?Sized>(&mut self, key: &Q) -> Option<V> {
        let id = self.table.id(key.as_ref())?;
        let prev = self.slots.get_mut(id.index())?.take();
        if prev.is_some() {
            self.len -= 1;
        }
        prev
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, &V)> {
        let paths = self.table.paths();
        self.slots
            .iter()
            .enumerate()
            .filter_map(move |(idx, slot)| Some((&paths[idx], slot.as_ref()?)))
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (&String, &mut V)> {
        let paths = self.table.paths();
        self.slots
            .iter_mut()
            .enumerate()
            .filter_map(move |(idx, slot)| Some((&paths[idx], slot.as_mut()?)))
    }

    pub(crate) fn keys(&self) -> FileKeys<'_, V> {
        FileKeys {
            paths: self.table.paths(),
            slots: &self.slots,
            pos: 0,
        }
    }

    pub(crate) fn into_keys(self) -> std::vec::IntoIter<String> {
        let paths = self.table.paths();
        let keys: Vec<String> = self
            .slots
            .into_iter()
            .enumerate()
            .filter_map(|(idx, slot)| slot.map(|_| paths[idx].clone()))
            .collect();
        keys.into_iter()
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        self.slots.iter().filter_map(Option::as_ref)
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.slots.iter_mut().filter_map(Option::as_mut)
    }
}

pub(crate) struct FileKeys<'a, V> {
    paths: &'a [String],
    slots: &'a [Option<V>],
    pos: usize,
}

impl<V> Clone for FileKeys<'_, V> {
    fn clone(&self) -> Self {
        Self {
            paths: self.paths,
            slots: self.slots,
            pos: self.pos,
        }
    }
}

impl<'a, V> Iterator for FileKeys<'a, V> {
    type Item = &'a String;

    fn next(&mut self) -> Option<Self::Item> {
        while self.pos < self.slots.len() {
            let idx = self.pos;
            self.pos += 1;
            if self.slots[idx].is_some() {
                return Some(&self.paths[idx]);
            }
        }
        None
    }
}

impl<V> std::fmt::Debug for FileKeys<'_, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.clone()).finish()
    }
}

#[cfg(test)]
impl<Q: AsRef<str> + ?Sized, V> std::ops::Index<&Q> for FileMap<V> {
    type Output = V;

    fn index(&self, key: &Q) -> &Self::Output {
        self.get(key)
            .unwrap_or_else(|| panic!("FileMap missing key {:?}", key.as_ref()))
    }
}

impl<V: PartialEq> PartialEq for FileMap<V> {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl<V: Eq> Eq for FileMap<V> {}

impl<V: Serialize> Serialize for FileMap<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len))?;
        for (key, value) in self.iter() {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

impl<'a, V> IntoIterator for &'a FileMap<V> {
    type Item = (&'a String, &'a V);
    type IntoIter = std::vec::IntoIter<(&'a String, &'a V)>;

    fn into_iter(self) -> Self::IntoIter {
        let mut items = Vec::with_capacity(self.len);
        items.extend(self.iter());
        items.into_iter()
    }
}

impl<'a, V> IntoIterator for &'a mut FileMap<V> {
    type Item = (&'a String, &'a mut V);
    type IntoIter = std::vec::IntoIter<(&'a String, &'a mut V)>;

    fn into_iter(self) -> Self::IntoIter {
        let mut items = Vec::with_capacity(self.len);
        let paths = self.table.paths();
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if let Some(value) = slot.as_mut() {
                items.push((&paths[idx], value));
            }
        }
        items.into_iter()
    }
}

/// Dense `u64`-word bitset over a [`FileTable`] replacing `BTreeSet<String>`.
#[derive(Clone, Debug)]
pub(crate) struct FileSet {
    table: Arc<FileTable>,
    bits: Vec<u64>,
    len: usize,
}

impl Default for FileSet {
    fn default() -> Self {
        Self {
            table: empty_table(),
            bits: Vec::new(),
            len: 0,
        }
    }
}

impl FileSet {
    pub(crate) fn with_table(table: Arc<FileTable>) -> Self {
        let words = table.len().div_ceil(64);
        Self {
            table,
            bits: vec![0; words],
            len: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn insert_id(&mut self, id: FileId) -> bool {
        let idx = id.index();
        let word = idx >> 6;
        if word >= self.bits.len() {
            self.bits.resize(word + 1, 0);
        }
        let mask = 1_u64 << (idx & 63);
        let was_unset = (self.bits[word] & mask) == 0;
        if was_unset {
            self.bits[word] |= mask;
            self.len += 1;
        }
        was_unset
    }

    pub(crate) fn insert(&mut self, key: impl AsRef<str>) -> bool {
        let key_ref = key.as_ref();
        if let Some(id) = self.table.id(key_ref) {
            return self.insert_id(id);
        }
        self.insert_uninterned(key_ref.to_owned())
    }

    #[cold]
    #[inline(never)]
    fn insert_uninterned(&mut self, key: String) -> bool {
        let old_members: Vec<String> = self.iter().cloned().collect();
        let mut paths: Vec<String> = self.table.paths().to_vec();
        paths.push(key.clone());
        let new_table = Arc::new(FileTable::new(paths));
        let mut rebuilt = Self::with_table(new_table);
        for existing in old_members {
            if let Some(id) = rebuilt.table.id(&existing) {
                rebuilt.insert_id(id);
            }
        }
        let added = rebuilt
            .table
            .id(&key)
            .is_some_and(|target_id| rebuilt.insert_id(target_id));
        *self = rebuilt;
        added
    }

    #[cfg(test)]
    pub(crate) fn contains<Q: AsRef<str> + ?Sized>(&self, key: &Q) -> bool {
        let Some(id) = self.table.id(key.as_ref()) else {
            return false;
        };
        let idx = id.index();
        self.bits
            .get(idx >> 6)
            .is_some_and(|word| (*word & (1_u64 << (idx & 63))) != 0)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &String> {
        let paths = self.table.paths();
        self.bits
            .iter()
            .enumerate()
            .flat_map(move |(word_idx, &word)| {
                let mut rem = word;
                std::iter::from_fn(move || {
                    if rem == 0 {
                        return None;
                    }
                    let bit = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    paths.get((word_idx << 6) + bit)
                })
            })
    }
}

impl PartialEq for FileSet {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl Eq for FileSet {}

impl<S: AsRef<str>> Extend<S> for FileSet {
    fn extend<T: IntoIterator<Item = S>>(&mut self, iter: T) {
        for item in iter {
            self.insert(item);
        }
    }
}

#[cfg(test)]
mod tests;
