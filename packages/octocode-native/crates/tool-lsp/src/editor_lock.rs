//! Lock files the Octocode editor extension writes (`<home>/ide/<pid>.json`)
//! and the choice of the one whose editor has the request's file open.
//!
//! A lock is trusted only when it is a regular file (never a symlink) the
//! current user owns and no one else can read (it carries the bridge's
//! bearer token), in a directory (never a symlink) the current user owns
//! and no one else can write. A candidate is live when
//! its process runs and one of its workspace folders contains the file.
//! Several live candidates are ordered, never filtered, by what the process
//! says about itself: an ancestor pid first, then the terminal the user
//! works in, then the most specific folder. The environment alone never
//! enables the rung: with no lock there is no candidate to order.
use serde::Deserialize;
use std::path::{Path, PathBuf};

mod directory;
pub(crate) use directory::Directory;
use directory::directory;
use octocode_engine::stamp::{SourceStamp, settle_clock};
use octocode_tools_shared::page_memo::PageMemo;

/// The lock file's `version` this client understands.
const LOCK_VERSION: u32 = 1;
/// Upper bound on an IDE bridge lock JSON file (64 KiB).
const LOCK_FILE_BYTE_LIMIT: u64 = 64 * 1024;

/// A lock file as the extension wrote it.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Lock {
    version: u32,
    pub(super) pid: u32,
    pub ide: String,
    pub port: u16,
    pub token: String,
    workspace_folders: Vec<PathBuf>,
    /// Why the file is not trusted, when it is not; never on the wire.
    #[serde(skip)]
    refusal: Option<String>,
}

/// The token is a credential: nothing that formats a lock shows it.
impl std::fmt::Debug for Lock {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Lock")
            .field("version", &self.version)
            .field("pid", &self.pid)
            .field("ide", &self.ide)
            .field("port", &self.port)
            .field("token", &"<redacted>")
            .field("workspace_folders", &self.workspace_folders)
            .field("refusal", &self.refusal)
            .finish()
    }
}

/// What the lock directory holds for one file.
pub(crate) enum Discovery {
    /// No lock directory, or no live lock whose folders contain the file:
    /// the rung does not apply, which is not a failure.
    Absent,
    /// The lock to use.
    Found(Box<Lock>),
    /// A lock that would have applied but is not trustworthy, with why: the
    /// rung failed, and its token was never read into a request.
    Refused(String),
}

/// What the process knows about the editor it runs under, to order
/// candidates with.
#[derive(Clone, Debug, Default)]
pub(crate) struct Hints {
    /// Pids of this process's ancestors, nearest first.
    pub ancestors: Vec<u32>,
    /// `TERM_PROGRAM` and `TERMINAL_EMULATOR`.
    pub(super) terminals: Vec<String>,
}

impl Hints {
    /// The hints of this process, read only when more than one candidate
    /// needs ordering ([`Self::of_process`] is the one place that reads the
    /// environment and the process table).
    pub(crate) fn of_process() -> Self {
        Self {
            ancestors: ancestors(std::process::id()),
            terminals: ["TERM_PROGRAM", "TERMINAL_EMULATOR"]
                .into_iter()
                .filter_map(|name| std::env::var(name).ok())
                .collect(),
        }
    }
}

/// Whether the lock directory exists and holds anything to judge (a
/// refusal included): the one stat a call with no editor pays, before any
/// work to resolve its workspace.
#[cfg(test)]
pub(crate) fn may_apply(home: &Path) -> bool {
    match inspect_directory(home) {
        Directory::Absent => false,
        Directory::Refused(_) => true,
        Directory::Files(files) => !files.is_empty(),
    }
}

/// Inspect `<home>/ide` once so callers can both skip early when absent/empty
/// and pass the listing into [`editor_lock_from_directory`] without running
/// `directory()` a second time.
pub(crate) fn inspect_directory(home: &Path) -> Directory {
    directory(&home.join("ide"))
}

fn discover_in(dir: Directory, file: &Path, hints: impl FnOnce() -> Hints) -> Discovery {
    let files = match dir {
        Directory::Absent => return Discovery::Absent,
        Directory::Refused(reason) => return Discovery::Refused(reason),
        Directory::Files(files) => files,
    };
    let mut live = Vec::new();
    let mut refused = None;
    for path in files {
        let (lock, canonical_folders) = match read(&path) {
            // A file that is not a lock of this protocol is not ours to judge.
            Read::Foreign => continue,
            // Not opened: only its name says whose editor it claims to be.
            Read::Symlink { pid, reason } => {
                if pid_alive(pid) {
                    refused.get_or_insert(reason);
                }
                continue;
            }
            Read::Lock {
                lock,
                canonical_folders,
            } => (lock, canonical_folders),
        };
        if !pid_alive(lock.pid) {
            continue;
        }
        let Some(depth) = folder_depth_in(&canonical_folders, file) else {
            continue;
        };
        match &lock.refusal {
            Some(reason) => {
                refused.get_or_insert_with(|| reason.clone());
            }
            None => live.push((depth, lock)),
        }
    }
    if live.is_empty() {
        return refused.map_or(Discovery::Absent, Discovery::Refused);
    }
    if live.len() > 1 {
        let hints = hints();
        live.sort_by_key(|(depth, lock)| lock.rank(&hints, *depth));
    }
    live.into_iter()
        .next()
        .map_or(Discovery::Absent, |(_, lock)| {
            Discovery::Found(Box::new(lock))
        })
}

/// Components of the most specific pre-canonicalized workspace folder that
/// contains `file`; `None` when no folder does.
fn folder_depth_in(canonical_folders: &[PathBuf], file: &Path) -> Option<usize> {
    canonical_folders
        .iter()
        .filter(|folder| file.starts_with(folder))
        .map(|folder| folder.components().count())
        .max()
}

fn canonicalize_folders(folders: &[PathBuf]) -> Vec<PathBuf> {
    folders
        .iter()
        .map(|folder| std::fs::canonicalize(folder).unwrap_or_else(|_| folder.clone()))
        .collect()
}

impl Lock {
    /// Sort key: ancestor pid, terminal match, then the most specific folder.
    fn rank(&self, hints: &Hints, depth: usize) -> (usize, bool, std::cmp::Reverse<usize>) {
        let ancestor = hints
            .ancestors
            .iter()
            .position(|pid| *pid == self.pid)
            .unwrap_or(usize::MAX);
        let terminal = !hints
            .terminals
            .iter()
            .any(|terminal| names_editor(terminal, &self.ide));
        (ancestor, terminal, std::cmp::Reverse(depth))
    }
}

/// Whether a terminal program (`vscode`, `JetBrains-JediTerm`) names the
/// editor called `ide` (`Visual Studio Code`, `IntelliJ IDEA`).
fn names_editor(terminal: &str, ide: &str) -> bool {
    let squash = |text: &str| {
        text.chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase()
    };
    let (terminal, ide) = (squash(terminal), squash(ide));
    !terminal.is_empty()
        && (ide.contains(&terminal)
            || terminal.contains(&ide)
            || (terminal == "vscode" && ide.contains("code")))
}

/// What one directory entry is.
enum Read {
    /// Not a lock of this protocol.
    Foreign,
    /// A lock, trusted or (with its `refusal`) not, with pre-canonicalized
    /// workspace folders.
    Lock {
        lock: Lock,
        canonical_folders: Vec<PathBuf>,
    },
    /// A symbolic link named like the lock of process `pid`: never opened.
    Symlink { pid: u32, reason: String },
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LockMetaKey {
    stamp: SourceStamp,
    #[cfg(unix)]
    uid: u32,
    #[cfg(unix)]
    mode: u32,
}

impl LockMetaKey {
    fn from_metadata(meta: &std::fs::Metadata, now: std::time::SystemTime) -> Option<Self> {
        let stamp = SourceStamp::settled(meta, now)?;
        #[cfg(unix)]
        let (uid, mode) = {
            use std::os::unix::fs::MetadataExt;
            (meta.uid(), meta.mode())
        };
        Some(Self {
            stamp,
            #[cfg(unix)]
            uid,
            #[cfg(unix)]
            mode,
        })
    }
}

#[derive(Clone)]
struct CachedLock {
    meta: LockMetaKey,
    parsed: Option<Lock>,
}

static LOCK_CACHE: PageMemo<CachedLock> = PageMemo::reusable();
const LOCK_CACHE_POLICY: &str = "editor-lock-file";

fn cached_lock_weight(path: &Path, parsed: Option<&Lock>) -> usize {
    let lock_bytes = parsed.map_or(0, |lock| {
        std::mem::size_of::<Lock>()
            + lock.ide.len()
            + lock.token.len()
            + lock.refusal.as_ref().map_or(0, String::len)
            + lock
                .workspace_folders
                .iter()
                .map(|p| p.as_os_str().len() + std::mem::size_of::<PathBuf>())
                .sum::<usize>()
    });
    path.as_os_str().len() + std::mem::size_of::<CachedLock>() + lock_bytes
}

/// Why the lock `path` was not used.
fn refusal(path: &Path, problem: &str) -> String {
    format!(
        "The IDE bridge lock {} {problem}; it was not used.",
        path.file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    )
}

/// The entry at `path`. A lock that is not safe to trust (see [`untrusted`])
/// keeps its `refusal` and loses its token; a symbolic link is not opened.
/// Settled regular lock files are memoized by `(path, SourceStamp, uid, mode)`
/// while `workspace_folders` are canonicalized fresh so repointed symlinks are
/// always observed.
fn read(path: &Path) -> Read {
    let Ok(entry) = std::fs::symlink_metadata(path) else {
        return Read::Foreign;
    };
    if entry.file_type().is_symlink() {
        return path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.parse().ok())
            .map_or(Read::Foreign, |pid| Read::Symlink {
                pid,
                reason: refusal(path, "is a symbolic link"),
            });
    }
    if !entry.is_file() {
        return Read::Foreign;
    }
    let key = path.to_string_lossy().into_owned();
    let now = settle_clock();
    let entry_key = LockMetaKey::from_metadata(&entry, now);
    if let Some(meta_key) = entry_key
        && let Some(cached) = LOCK_CACHE
            .get(&key, LOCK_CACHE_POLICY, |cached| {
                (cached.meta == meta_key).then(|| cached.parsed.clone())
            })
            .flatten()
    {
        return match cached {
            Some(lock) => {
                let canonical_folders = canonicalize_folders(&lock.workspace_folders);
                Read::Lock {
                    lock,
                    canonical_folders,
                }
            }
            None => Read::Foreign,
        };
    }
    let Ok(file) = open_without_following(path) else {
        return Read::Foreign;
    };
    let Some(metadata) = file.metadata().ok().filter(std::fs::Metadata::is_file) else {
        return Read::Foreign;
    };
    let opened_key = LockMetaKey::from_metadata(&metadata, now);
    let parsed = (|| {
        let bytes = octocode_io::read::read_limited(file, LOCK_FILE_BYTE_LIMIT)
            .ok()
            .flatten()?;
        let text = String::from_utf8(bytes).ok()?;
        let mut lock = serde_json::from_str::<Lock>(&text)
            .ok()
            .filter(|lock| lock.version == LOCK_VERSION && !lock.token.is_empty())?;
        if let Some(problem) = untrusted(&metadata) {
            lock.token.clear();
            lock.refusal = Some(refusal(path, problem));
        }
        Some(lock)
    })();
    match opened_key {
        Some(meta_key) => {
            let weight = cached_lock_weight(path, parsed.as_ref());
            LOCK_CACHE.put(
                key,
                LOCK_CACHE_POLICY.to_owned(),
                weight,
                CachedLock {
                    meta: meta_key,
                    parsed: parsed.clone(),
                },
            );
        }
        None => LOCK_CACHE.evict(&key),
    }
    match parsed {
        Some(lock) => {
            let canonical_folders = canonicalize_folders(&lock.workspace_folders);
            Read::Lock {
                lock,
                canonical_folders,
            }
        }
        None => Read::Foreign,
    }
}

/// Opens `path` unless it is a symbolic link by then (it was not one when
/// its entry was read).
#[cfg(unix)]
fn open_without_following(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

#[cfg(not(unix))]
fn open_without_following(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(path)
}

/// Why a lock file cannot be trusted with the bridge's token.
#[cfg(unix)]
fn untrusted(metadata: &std::fs::Metadata) -> Option<&'static str> {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    if metadata.uid() != unsafe { libc::geteuid() } {
        return Some("is not owned by the current user");
    }
    (metadata.mode() & 0o077 != 0).then_some("is accessible to its group or others")
}

/// Windows keeps the file in the user's profile; its ACLs are not read.
#[cfg(not(unix))]
fn untrusted(_: &std::fs::Metadata) -> Option<&'static str> {
    None
}

/// Whether a process with `pid` runs. PID 0 is never a valid editor process
/// (on Unix `kill(0, 0)` would probe our own process group).
#[cfg(unix)]
pub(crate) fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let Ok(raw) = libc::pid_t::try_from(pid) else {
        return false;
    };
    // SAFETY: signal 0 only checks that the process exists and may be signalled.
    let signalled = unsafe { libc::kill(raw, 0) } == 0;
    // EPERM: the process exists but belongs to another user.
    signalled || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(windows)]
pub(crate) fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: the handle is owned here and closed exactly once.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code = 0;
        let queried = GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        queried && i32::try_from(code) == Ok(STILL_ACTIVE)
    }
}

/// The parent chain of `pid`, nearest first, read from the kernel's process
/// table (no child process): empty where this platform offers no read, which
/// only loses the ancestor preference.
#[cfg(unix)]
fn ancestors(pid: u32) -> Vec<u32> {
    let mut chain = Vec::new();
    let mut next = pid;
    while let Some(parent) = octocode_engine::process::parent_pid(next)
        .filter(|parent| *parent > 1 && !chain.contains(parent))
    {
        chain.push(parent);
        next = parent;
    }
    chain
}

#[cfg(not(unix))]
fn ancestors(_: u32) -> Vec<u32> {
    Vec::new()
}

/// The editor lock that answers for `path` (canonical) in `workspace`, reusing
/// an already-inspected [`Directory`] so `<home>/ide` is checked once per
/// request: none for code Octocode fetched (no editor is asked about code the
/// server rung would refuse to open), else the live, trusted lock whose
/// folders hold the file.
pub(crate) fn editor_lock_from_directory(
    discovery: &octocode_lsp::config::LspDiscoveryOptions,
    dir: Directory,
    path: &str,
    workspace: &str,
    hints: impl FnOnce() -> Hints,
) -> Discovery {
    if discovery.opens_fetched_code(path, workspace) {
        return Discovery::Absent;
    }
    discover_in(dir, Path::new(path), hints)
}

#[cfg(test)]
mod tests;
