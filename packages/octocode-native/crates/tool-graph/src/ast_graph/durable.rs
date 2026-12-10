//! How graph state reaches the disk. Snapshots and extraction checkpoints are
//! rebuilt when lost and hash-checked when read, so a commit point only has to
//! order its writes before the next one ([`Durability::Ordered`]), never flush
//! the device's whole cache ([`Durability::Full`], `F_FULLFSYNC` on Apple).
//! Every sync a graph write asks for goes through here.
use octocode_io::atomic::Durability;
use std::fs::File;
use std::io;
use std::path::Path;

/// What every graph commit point asks of the disk.
pub(crate) const GRAPH: Durability = Durability::Ordered;

/// [`octocode_io::atomic::write_atomic`] at [`GRAPH`]: the file, then its
/// directory.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    synced(path);
    if let Some(parent) = path.parent() {
        synced(parent);
    }
    octocode_io::atomic::write_atomic(path, bytes, GRAPH)
}

/// The directory `path` at [`GRAPH`]: an entry created, renamed or removed
/// in it is ordered before later writes.
pub(crate) fn sync_dir(path: &Path) -> io::Result<()> {
    synced(path);
    octocode_io::atomic::sync_dir(path, GRAPH)
}

/// `file`, open at `path`, at [`GRAPH`].
pub(crate) fn sync_file(file: &File, path: &Path) -> io::Result<()> {
    synced(path);
    octocode_io::atomic::sync_file(file, GRAPH)
}

#[cfg(test)]
thread_local! {
    static SYNCED: std::cell::RefCell<Vec<std::path::PathBuf>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn synced(path: &Path) {
    SYNCED.with(|synced| synced.borrow_mut().push(path.to_path_buf()));
}

#[cfg(not(test))]
const fn synced(_: &Path) {}

/// `work`'s result and the paths it synced on this thread, in order.
#[cfg(test)]
pub(crate) fn syncs_during<R>(work: impl FnOnce() -> R) -> (R, Vec<std::path::PathBuf>) {
    let before = SYNCED.with(|synced| synced.borrow().len());
    let result = work();
    let synced = SYNCED.with(|synced| synced.borrow_mut().split_off(before));
    (result, synced)
}
