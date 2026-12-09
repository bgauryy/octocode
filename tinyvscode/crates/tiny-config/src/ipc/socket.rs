//! Where window sockets live, and how the proxy finds the window of a folder.
//!
//! A window serving root `R` with process id `P` listens on `<home>/run/<hash of canonical R>-<P>.sock`
//! (`home` is the app's home folder, `~/.tinyeditor` by default). The hash is FNV-1a 64 of the
//! path's bytes, as 16 hex digits: stable across builds and platforms, and not a secret, since
//! the folder's mode 0700 is what keeps other users out.
//!
//! A socket path must fit `sockaddr_un` ([`MAX_SOCKET_PATH`] bytes), which a long home folder
//! exceeds. Then the socket goes to `/tmp/tinyeditor-<uid>/<hash of home and root>-<P>.sock`, a
//! folder of mode 0700 that is refused when another user could have made or opened it.
//! [`bind_path`] chooses between the two; it is the one call the app makes.
//!
//! The proxy finds a window by [`discover`]: the deepest canonical ancestor of its current folder
//! that has a socket in either folder wins, and of several sockets for one folder the newest file. It opens no
//! connection to choose and never deletes a file; a stale socket is reported by the failed call.
//! `TINYEDITOR_SOCKET` ([`SOCKET_ENV`]) names the socket directly; terminals the app starts set it.
//!
//! On Unix the endpoint is a domain socket; elsewhere it is an authenticated `127.0.0.1` loopback
//! token file managed through [`LocalListener`] and [`LocalStream`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};

pub use super::{LocalListener, LocalStream};

/// The variable that names the window socket directly.
pub const SOCKET_ENV: &str = "TINYEDITOR_SOCKET";

/// Bytes of `sockaddr_un.sun_path` on this platform, its NUL terminator included.
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
pub const SUN_PATH_LEN: usize = 104;
/// Bytes of `sockaddr_un.sun_path` on this platform, its NUL terminator included.
#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
)))]
pub const SUN_PATH_LEN: usize = 108;

/// The longest socket path that can be bound here, in bytes.
pub const MAX_SOCKET_PATH: usize = SUN_PATH_LEN - 1;

/// FNV-1a, 64 bits.
pub const FNV1A64_INIT: u64 = 0xcbf2_9ce4_8422_2325;

pub fn fnv1a64_step(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |acc, byte| {
        (acc ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    fnv1a64_step(FNV1A64_INIT, bytes)
}

/// The 16 hex digits naming a root's sockets. `root` should be canonical.
pub fn root_hash(root: &Path) -> String {
    format!("{:016x}", fnv1a64(root.as_os_str().as_encoded_bytes()))
}

/// The folder holding the sockets.
pub fn run_dir(home: &Path) -> PathBuf {
    home.join("run")
}

/// Creates the run folder (and `home`) when missing, setting mode `0700` on Unix. Refuses a run
/// folder that is a symbolic link or not a directory.
pub fn create_run_dir(home: &Path) -> Result<PathBuf> {
    let dir = run_dir(home);
    #[cfg(unix)]
    {
        use std::fs::{self, DirBuilder, Permissions};
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        fs::create_dir_all(home).with_context(|| format!("creating {}", home.display()))?;
        if fs::symlink_metadata(&dir).is_err() {
            let created = DirBuilder::new().mode(0o700).create(&dir);
            if let Err(err) = created
                && err.kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(err).with_context(|| format!("creating {}", dir.display()));
            }
        }
        let meta =
            fs::symlink_metadata(&dir).with_context(|| format!("reading {}", dir.display()))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            bail!(
                "{} is not a folder; remove it so tinyeditor can make its socket folder",
                dir.display()
            );
        }
        // The umask may have narrowed the mode, or the folder predates this rule.
        fs::set_permissions(&dir, Permissions::from_mode(0o700))
            .with_context(|| format!("setting the mode of {} to 0700", dir.display()))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let meta = std::fs::symlink_metadata(&dir)
            .with_context(|| format!("reading {}", dir.display()))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            bail!(
                "{} is not a folder; remove it so tinyeditor can make its socket folder",
                dir.display()
            );
        }
    }
    Ok(dir)
}

/// Refuses a socket path too long for `sockaddr_un`, naming the limit.
pub fn check_socket_path(path: &Path) -> Result<()> {
    let length = path.as_os_str().as_encoded_bytes().len();
    if length > MAX_SOCKET_PATH {
        bail!(
            "the socket path {} is {length} bytes; this platform allows at most {MAX_SOCKET_PATH}. Use a shorter \
             tinyeditor home folder",
            path.display()
        );
    }
    Ok(())
}

/// The socket path of the window serving `root` as process `pid`. `root` is canonicalized here.
pub fn socket_path(home: &Path, root: &Path, pid: u32) -> Result<PathBuf> {
    let root = root
        .canonicalize()
        .with_context(|| format!("resolving {}", root.display()))?;
    let path = run_dir(home).join(format!("{}-{pid}.sock", root_hash(&root)));
    #[cfg(unix)]
    check_socket_path(&path)?;
    Ok(path)
}

/// The base of the short per-user fallback folder, `/tmp`.
pub const FALLBACK_BASE: &str = "/tmp";

/// The 16 hex digits naming a window's sockets in the fallback folder: home and root together,
/// so windows of different homes sharing the folder never collide. Both should be canonical.
pub fn home_root_hash(home: &Path, root: &Path) -> String {
    let h = fnv1a64_step(FNV1A64_INIT, home.as_os_str().as_encoded_bytes());
    let h = fnv1a64_step(h, &[0]);
    let h = fnv1a64_step(h, root.as_os_str().as_encoded_bytes());
    format!("{h:016x}")
}

/// The fallback folder of user `uid` under `base`: `<base>/tinyeditor-<uid>`.
pub fn fallback_dir(base: &Path, uid: u32) -> PathBuf {
    base.join(format!("tinyeditor-{uid}"))
}

/// The path the window binds for `root` as process `pid`, with its folder created and a leftover
/// socket of that exact name (same pid, so an earlier killed process) removed: the one call the
/// app needs. Normally `<home>/run/<hash of root>-<pid>.sock` (the run folder is created with
/// mode 0700). When that path is too long for the platform (a long home folder), it is
/// `/tmp/tinyeditor-<uid>/<hash of home and root>-<pid>.sock` instead; that folder is created
/// with mode 0700 and refused when it is a symbolic link, not a folder, owned by another user or
/// open to group or others, since anyone can create names in `/tmp`.
pub fn bind_path(home: &Path, root: &Path, pid: u32) -> Result<PathBuf> {
    bind_path_in(home, root, pid, Path::new(FALLBACK_BASE))
}

/// [`bind_path`] with another base for the fallback folder.
pub fn bind_path_in(home: &Path, root: &Path, pid: u32, fallback_base: &Path) -> Result<PathBuf> {
    let path = choose_path(home, root, pid, fallback_base)?;
    remove_leftover_socket(&path)?;
    Ok(path)
}

/// Removes a socket file left at `path` by an earlier process with the same pid that was killed
/// before it could clean up. The pid in the name makes the file this process's own. Anything
/// that is not a socket is left alone, and the bind then reports it.
fn remove_leftover_socket(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        if let Ok(meta) = std::fs::symlink_metadata(path)
            && meta.file_type().is_socket()
        {
            std::fs::remove_file(path)
                .with_context(|| format!("removing the leftover socket {}", path.display()))?;
        }
    }
    #[cfg(not(unix))]
    {
        if let Ok(meta) = std::fs::symlink_metadata(path)
            && meta.file_type().is_file()
        {
            std::fs::remove_file(path)
                .with_context(|| format!("removing the leftover endpoint {}", path.display()))?;
        }
    }
    Ok(())
}

fn choose_path(home: &Path, root: &Path, pid: u32, fallback_base: &Path) -> Result<PathBuf> {
    let run = create_run_dir(home)?;
    // The published endpoint is inherited by children that can start in another directory.
    let run = std::path::absolute(&run).with_context(|| format!("resolving {}", run.display()))?;
    let root = root
        .canonicalize()
        .with_context(|| format!("resolving {}", root.display()))?;
    let path = run.join(format!("{}-{pid}.sock", root_hash(&root)));
    #[cfg(not(unix))]
    {
        let _ = fallback_base;
        return Ok(path);
    }
    #[cfg(unix)]
    {
        if check_socket_path(&path).is_ok() {
            return Ok(path);
        }
        // The run folder is ours: `create_run_dir` could set its mode, which needs ownership.
        let uid = owner(&std::fs::metadata(&run)?);
        let home = home
            .canonicalize()
            .with_context(|| format!("resolving {}", home.display()))?;
        let dir = fallback_dir(fallback_base, uid);
        create_private_dir(&dir, uid)?;
        let path = dir.join(format!("{}-{pid}.sock", home_root_hash(&home, &root)));
        check_socket_path(&path)?;
        Ok(path)
    }
}

#[cfg(unix)]
pub fn owner(meta: &std::fs::Metadata) -> u32 {
    std::os::unix::fs::MetadataExt::uid(meta)
}

#[cfg(not(unix))]
pub fn owner(_meta: &std::fs::Metadata) -> u32 {
    0
}

#[cfg(unix)]
fn mode(meta: &std::fs::Metadata) -> u32 {
    std::os::unix::fs::MetadataExt::mode(meta) & 0o7777
}

#[cfg(not(unix))]
fn mode(_meta: &std::fs::Metadata) -> u32 {
    0
}

/// Creates `dir` with mode 0700 when missing, then checks it with [`check_private_dir`].
pub fn create_private_dir(dir: &Path, uid: u32) -> Result<()> {
    #[cfg(unix)]
    if std::fs::symlink_metadata(dir).is_err() {
        use std::os::unix::fs::DirBuilderExt;
        // Another user may create it first; the check below then refuses it.
        let created = std::fs::DirBuilder::new().mode(0o700).create(dir);
        if let Err(err) = created
            && err.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(err).with_context(|| format!("creating {}", dir.display()));
        }
    }
    check_private_dir(dir, uid)
}

/// Refuses `dir` unless it is a real folder (not a symbolic link) owned by `uid` with no group or
/// other permission bits. Nothing is changed or deleted.
pub fn check_private_dir(dir: &Path, uid: u32) -> Result<()> {
    let meta =
        std::fs::symlink_metadata(dir).with_context(|| format!("reading {}", dir.display()))?;
    let shown = dir.display();
    if meta.file_type().is_symlink() {
        bail!("{shown} is a symbolic link; tinyeditor will not put its socket there. Remove it");
    }
    if !meta.is_dir() {
        bail!("{shown} is not a folder; tinyeditor will not put its socket there. Remove it");
    }
    if owner(&meta) != uid {
        bail!(
            "{shown} belongs to user {}, not to you ({uid}); tinyeditor will not put its socket there",
            owner(&meta)
        );
    }
    if mode(&meta) & 0o077 != 0 {
        bail!(
            "{shown} has mode {:o}, open to other users; tinyeditor needs 0700. Run `chmod 700 {shown}`",
            mode(&meta)
        );
    }
    Ok(())
}

/// The hash of a socket named `<16 hex>-<pid>.sock`.
fn hash_of_name(name: &str) -> Option<&str> {
    let (hash, rest) = name.split_once('-')?;
    let pid = rest.strip_suffix(".sock")?;
    let valid = hash.len() == 16
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && !pid.is_empty()
        && pid.bytes().all(|b| b.is_ascii_digit());
    valid.then_some(hash)
}

/// A socket file: when it changed, its name (to break ties), its path.
type Candidate = (SystemTime, String, PathBuf);

/// The sockets of each hash in `dir`, newest first; empty when `dir` does not exist.
fn sockets_by_hash(dir: &Path) -> Result<HashMap<String, Vec<Candidate>>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(err) => return Err(err).with_context(|| format!("listing {}", dir.display())),
    };
    let mut by_hash: HashMap<String, Vec<Candidate>> = HashMap::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(hash) = hash_of_name(&name) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            continue;
        }
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        by_hash
            .entry(hash.to_owned())
            .or_default()
            .push((modified, name.clone(), entry.path()));
    }
    for sockets in by_hash.values_mut() {
        sockets.sort_by(|a, b| (&b.0, &b.1).cmp(&(&a.0, &a.1)));
    }
    Ok(by_hash)
}

/// The socket of the window for `cwd`: the first of [`candidates`]. `None` when there is none.
pub fn discover(home: &Path, cwd: &Path) -> Result<Option<PathBuf>> {
    discover_in(home, cwd, Path::new(FALLBACK_BASE))
}

/// [`discover`] with another base for the fallback folder.
pub fn discover_in(home: &Path, cwd: &Path, fallback_base: &Path) -> Result<Option<PathBuf>> {
    Ok(candidates_in(home, cwd, fallback_base)?.into_iter().next())
}

/// Every socket that may serve `cwd`, in the order to try them: `cwd`'s canonical ancestors
/// deepest first, and for each its sockets newest first. It looks in the home's run folder and
/// in the fallback folder [`bind_path`] uses for long homes, there only at names hashed with this
/// home, and only when that folder passes the same checks as when it was made. A window killed
/// without cleanup leaves its file behind, so a caller tries the next one when a connection is
/// refused. Nothing is opened or deleted here.
pub fn candidates(home: &Path, cwd: &Path) -> Result<Vec<PathBuf>> {
    candidates_in(home, cwd, Path::new(FALLBACK_BASE))
}

/// [`candidates`] with another base for the fallback folder.
pub fn candidates_in(home: &Path, cwd: &Path, fallback_base: &Path) -> Result<Vec<PathBuf>> {
    let cwd = cwd
        .canonicalize()
        .with_context(|| format!("resolving {}", cwd.display()))?;
    let run = run_dir(home);
    let mut in_home = sockets_by_hash(&run)?;
    // A window made the run folder before any fallback socket, so its owner names the user.
    let fallback = if cfg!(unix) {
        match (std::fs::symlink_metadata(&run), home.canonicalize()) {
            (Ok(meta), Ok(home)) if meta.is_dir() => {
                let dir = fallback_dir(fallback_base, owner(&meta));
                match check_private_dir(&dir, owner(&meta)) {
                    Ok(()) => Some((home, sockets_by_hash(&dir)?)),
                    Err(_) => None,
                }
            }
            _ => None,
        }
    } else {
        None
    };
    let (home, mut in_fallback) = fallback.unwrap_or_default();
    let mut ordered = Vec::new();
    for folder in cwd.ancestors() {
        let mut here = in_home.remove(&root_hash(folder)).unwrap_or_default();
        here.extend(
            in_fallback
                .remove(&home_root_hash(&home, folder))
                .unwrap_or_default(),
        );
        here.sort_by(|a, b| (&b.0, &b.1).cmp(&(&a.0, &a.1)));
        ordered.extend(here.into_iter().map(|(_, _, path)| path));
    }
    Ok(ordered)
}
