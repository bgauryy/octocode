//! The memory a Linux process may use: the host's `MemTotal` or, when smaller,
//! the tightest finite memory limit of the cgroups the process belongs to and
//! of their visible ancestors.
//!
//! Membership comes from `/proc/self/cgroup`, controller mounts from
//! `/proc/self/mountinfo`; a cgroup path maps into a mount only when it lies
//! under that mount's root, so a cgroup outside this namespace's view (`/..`)
//! or a bind mount of another subtree is never read. Limits are hierarchical:
//! an ancestor's limit binds every descendant, so the leaf and each ancestor
//! up to the mount point are read. When membership or mounts cannot be read,
//! the limits at the conventional mount point are read instead. Every path is
//! read through `read`, so tests supply file contents.

use std::path::{Component, Path, PathBuf};

/// Reads a file's text; `None` when it is absent or unreadable.
pub(super) type Read<'a> = &'a dyn Fn(&Path) -> Option<String>;

const MIB: u64 = 1024 * 1024;

/// Where cgroup controllers are conventionally mounted; read only when
/// membership or mounts cannot be resolved.
const FALLBACK_ROOT: &str = "/sys/fs/cgroup";

/// Limits at or above this are "no limit": cgroup v1 reports unlimited as a
/// page-rounded `i64::MAX`.
const UNLIMITED_BYTES: u64 = 1 << 62;

/// What one memory-limit file says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Limit {
    /// The file is absent or unreadable (the v2 root cgroup has none).
    Missing,
    /// `max`, or a value at or past [`UNLIMITED_BYTES`].
    Unlimited,
    /// Not a positive byte count.
    Malformed,
    /// A finite limit in bytes.
    Bytes(u64),
}

impl Limit {
    pub(super) fn parse(text: Option<&str>) -> Self {
        let Some(text) = text.map(str::trim) else {
            return Self::Missing;
        };
        if text == "max" {
            return Self::Unlimited;
        }
        match text.parse::<u64>() {
            Ok(0) | Err(_) => Self::Malformed,
            Ok(bytes) if bytes >= UNLIMITED_BYTES => Self::Unlimited,
            Ok(bytes) => Self::Bytes(bytes),
        }
    }
}

/// The memory this process may use in MiB; `None` when `/proc/meminfo` has
/// no `MemTotal`.
pub(super) fn memory_mb(read: Read<'_>) -> Option<u64> {
    let total = meminfo_total_mb(&read(Path::new("/proc/meminfo"))?)?;
    Some(
        limit_files(read)
            .iter()
            .filter_map(|file| match Limit::parse(read(file).as_deref()) {
                Limit::Bytes(bytes) => Some(bytes / MIB),
                Limit::Missing | Limit::Unlimited | Limit::Malformed => None,
            })
            .fold(total, u64::min),
    )
}

/// `MemTotal` of a `/proc/meminfo` text, in MiB.
pub(super) fn meminfo_total_mb(meminfo: &str) -> Option<u64> {
    let kib = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?;
    Some(kib / 1024)
}

/// Every memory-limit file that binds this process: its cgroup's and each
/// visible ancestor's, per controller hierarchy that holds memory.
pub(super) fn limit_files(read: Read<'_>) -> Vec<PathBuf> {
    let resolved = read(Path::new("/proc/self/cgroup"))
        .zip(read(Path::new("/proc/self/mountinfo")))
        .map(|(membership, mounts)| resolve(&membership, &mounts))
        .unwrap_or_default();
    if !resolved.is_empty() {
        return resolved;
    }
    let root = Path::new(FALLBACK_ROOT);
    vec![
        root.join(Hierarchy::V2.limit_file()),
        root.join("memory").join(Hierarchy::V1.limit_file()),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hierarchy {
    /// The unified hierarchy (`0::/path`, filesystem `cgroup2`).
    V2,
    /// A v1 hierarchy that holds the `memory` controller.
    V1,
}

impl Hierarchy {
    fn limit_file(self) -> &'static str {
        match self {
            Self::V2 => "memory.max",
            Self::V1 => "memory.limit_in_bytes",
        }
    }
}

struct Mount {
    hierarchy: Hierarchy,
    /// The cgroup path this mount shows at its mount point.
    root: PathBuf,
    point: PathBuf,
}

impl Mount {
    /// One `/proc/self/mountinfo` line, if it mounts a hierarchy that holds
    /// memory: `id parent dev root point options [optional…] - fstype source
    /// super-options`.
    fn parse(line: &str) -> Option<Self> {
        let fields: Vec<&str> = line.split(' ').collect();
        let separator = fields.iter().skip(6).position(|field| *field == "-")? + 6;
        let fstype = *fields.get(separator + 1)?;
        let hierarchy = match fstype {
            "cgroup2" => Hierarchy::V2,
            "cgroup"
                if fields
                    .get(separator + 3)?
                    .split(',')
                    .any(|option| option == "memory") =>
            {
                Hierarchy::V1
            }
            _ => return None,
        };
        Some(Self {
            hierarchy,
            root: PathBuf::from(unescape(fields.get(3)?)),
            point: PathBuf::from(unescape(fields.get(4)?)),
        })
    }

    /// The directory of cgroup `path` under this mount, when the mount shows it.
    fn locate(&self, path: &Path) -> Option<PathBuf> {
        if path
            .components()
            .any(|component| component == Component::ParentDir)
        {
            return None;
        }
        Some(self.point.join(path.strip_prefix(&self.root).ok()?))
    }
}

/// The limit files of every membership line's cgroup and its ancestors up to
/// each mount point that shows it.
fn resolve(membership: &str, mountinfo: &str) -> Vec<PathBuf> {
    let mounts: Vec<Mount> = mountinfo.lines().filter_map(Mount::parse).collect();
    let mut files = Vec::new();
    for line in membership.lines() {
        let mut parts = line.splitn(3, ':');
        let (Some(id), Some(controllers), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let hierarchy = if id == "0" && controllers.is_empty() {
            Hierarchy::V2
        } else if controllers.split(',').any(|name| name == "memory") {
            Hierarchy::V1
        } else {
            continue;
        };
        let path = Path::new(path);
        for mount in mounts.iter().filter(|mount| mount.hierarchy == hierarchy) {
            let Some(leaf) = mount.locate(path) else {
                continue;
            };
            files.extend(
                std::iter::successors(Some(leaf.as_path()), |dir| dir.parent())
                    .take_while(|dir| dir.starts_with(&mount.point))
                    .map(|dir| dir.join(hierarchy.limit_file())),
            );
        }
    }
    files
}

/// Undo mountinfo's octal escapes (`\040` for a space, `\134` for `\`).
fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let octal = bytes
            .get(index + 1..index + 4)
            .filter(|digits| {
                bytes[index] == b'\\' && digits.iter().all(|d| (b'0'..=b'7').contains(d))
            })
            .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 8).ok());
        if let Some(byte) = octal {
            out.push(byte);
            index += 4;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
