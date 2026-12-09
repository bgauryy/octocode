//! What a panic leaves behind.
//!
//! The release build ends the process on a panic, on any thread (`panic = "abort"`), so the
//! panic hook is the last code that runs. It appends what happened to `<home>/crash.log` and
//! writes the text of every unsaved buffer it was given ([`Drafts`]) to a folder of its own
//! under `<home>/recovery/`. The next start says once where that text is ([`take_report`]).

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, TryLockError};

/// The crash log starts over once it has passed this size.
const MAX_LOG_BYTES: u64 = 256 * 1024;
/// How many crash folders are kept; a start removes the older ones.
const KEPT_CRASHES: usize = 5;
/// The longest file name a kept text gets, in bytes.
const MAX_NAME_BYTES: usize = 96;
const LOG: &str = "crash.log";
const RECOVERY: &str = "recovery";
const INDEX: &str = "index.json";
/// In a crash folder once the user was told about it.
const SEEN: &str = "seen";

/// The text of buffers with unsaved edits that nothing is about to save, by file. The window
/// keeps it current; the panic hook writes it out.
#[derive(Default)]
pub struct Drafts {
    texts: Mutex<HashMap<PathBuf, (u64, Arc<str>)>>,
}

impl Drafts {
    fn texts(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, (u64, Arc<str>)>> {
        self.texts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the text kept for `path` is that of `revision`.
    pub fn has(&self, path: &Path, revision: u64) -> bool {
        self.texts()
            .get(path)
            .is_some_and(|(kept, _)| *kept == revision)
    }

    pub fn keep(&self, path: &Path, revision: u64, text: Arc<str>) {
        self.texts().insert(path.to_path_buf(), (revision, text));
    }

    /// Drops the text of every file `wanted` does not name: it was saved, or its tab closed.
    pub fn retain(&self, mut wanted: impl FnMut(&Path) -> bool) {
        self.texts().retain(|path, _| wanted(path));
    }

    pub fn is_empty(&self) -> bool {
        self.texts().is_empty()
    }

    /// The drafts, for the panic hook. It never waits: when the thread that panicked holds
    /// the lock, there is nothing to take.
    fn taken(&self) -> Vec<(PathBuf, Arc<str>)> {
        let texts = match self.texts.try_lock() {
            Ok(texts) => texts,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return Vec::new(),
        };
        texts
            .iter()
            .map(|(path, (_, text))| (path.clone(), Arc::clone(text)))
            .collect()
    }
}

/// Installs this process's panic hook and returns the drafts it will write out.
pub fn install(home: &Path) -> Arc<Drafts> {
    let drafts = Arc::new(Drafts::default());
    let (home, kept) = (home.to_path_buf(), Arc::clone(&drafts));
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info
            .location()
            .map(|at| format!("{}:{}:{}", at.file(), at.line(), at.column()));
        let what = info.payload_as_str().unwrap_or("(no message)");
        let thread = std::thread::current();
        report(&home, &entry(what, place.as_deref(), thread.name()), &kept);
        previous(info);
    }));
    drafts
}

fn entry(what: &str, place: Option<&str>, thread: Option<&str>) -> String {
    format!(
        "tinyeditor {} panicked on thread {} at {}: {}",
        env!("CARGO_PKG_VERSION"),
        thread.unwrap_or("(unnamed)"),
        place.unwrap_or("(unknown)"),
        what.replace('\n', " "),
    )
}

/// One crash: a line in the log and, when there are drafts, a folder with their text. It runs
/// in the panic hook, so it neither waits nor fails: a step that cannot be done is skipped.
fn report(home: &Path, entry: &str, drafts: &Drafts) {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let mut line = format!("{stamp} {entry}");
    if let Some(folder) = write_drafts(home, stamp, &drafts.taken()) {
        line.push_str("; unsaved text kept in ");
        line.push_str(&folder.to_string_lossy());
    }
    append_log(&home.join(LOG), &line);
}

fn append_log(log: &Path, line: &str) {
    let full = std::fs::metadata(log).is_ok_and(|meta| meta.len() > MAX_LOG_BYTES);
    let mut options = private_file();
    options.create(true);
    if full {
        options.write(true).truncate(true);
    } else {
        options.append(true);
    }
    if let Ok(mut file) = options.open(log) {
        let _ = writeln!(file, "{line}");
    }
}

/// Writes each draft to `<home>/recovery/<stamp>-<pid>/<n>-<file name>` and an index that
/// names the file each one belongs to. Returns the folder when it holds any text.
fn write_drafts(home: &Path, stamp: u64, drafts: &[(PathBuf, Arc<str>)]) -> Option<PathBuf> {
    if drafts.is_empty() {
        return None;
    }
    let folder = home
        .join(RECOVERY)
        .join(format!("{stamp}-{}", std::process::id()));
    private_dir(&folder).ok()?;
    let mut index = Vec::new();
    for (n, (path, text)) in drafts.iter().enumerate() {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default();
        let name = &name[..name.floor_char_boundary(MAX_NAME_BYTES)];
        let file = format!("{n}-{name}");
        let written = private_file()
            .write(true)
            .create_new(true)
            .open(folder.join(&file))
            .and_then(|mut out| out.write_all(text.as_bytes()));
        if written.is_ok() {
            index.push(serde_json::json!({ "file": file, "path": path.to_string_lossy() }));
        }
    }
    if index.is_empty() {
        return None;
    }
    if let Ok(mut out) = private_file()
        .write(true)
        .create_new(true)
        .open(folder.join(INDEX))
    {
        let _ = out.write_all(serde_json::Value::Array(index).to_string().as_bytes());
    }
    Some(folder)
}

/// Files only their owner reads: a kept text is as private as the file it came from.
fn private_file() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// A crash folder's name is `<seconds>-<process id>`; anything else under `recovery/` is not
/// one of ours and is left alone.
fn crash_stamp(name: &std::ffi::OsStr) -> Option<(u64, u32)> {
    let (stamp, pid) = name.to_str()?.split_once('-')?;
    Some((stamp.parse().ok()?, pid.parse().ok()?))
}

/// What the last crash left behind, as a sentence for the user, told once. Run at start: it
/// also removes all but the newest [`KEPT_CRASHES`] crash folders.
pub fn take_report(home: &Path) -> Option<String> {
    let mut crashes: Vec<((u64, u32), PathBuf)> = std::fs::read_dir(home.join(RECOVERY))
        .ok()?
        .filter_map(Result::ok)
        .filter(|found| found.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|found| Some((crash_stamp(&found.file_name())?, found.path())))
        .collect();
    crashes.sort_unstable_by_key(|(stamp, _)| std::cmp::Reverse(*stamp));
    for (_, old) in crashes.iter().skip(KEPT_CRASHES) {
        let _ = std::fs::remove_dir_all(old);
    }
    let (_, newest) = crashes.first()?;
    if newest.join(SEEN).exists() {
        return None;
    }
    let index = std::fs::read(newest.join(INDEX)).ok()?;
    let files = serde_json::from_slice::<Vec<serde_json::Value>>(&index)
        .ok()?
        .len();
    private_file()
        .write(true)
        .create(true)
        .truncate(true)
        .open(newest.join(SEEN))
        .ok()?;
    Some(format!(
        "tinyeditor stopped unexpectedly. The unsaved text of {files} {} was kept in {}; what \
         went wrong is in {}",
        if files == 1 { "file" } else { "files" },
        newest.display(),
        home.join(LOG).display(),
    ))
}

#[cfg(test)]
mod tests;
