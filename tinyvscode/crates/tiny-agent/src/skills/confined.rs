use anyhow::Context;
use anyhow::Result;
use std::{fs::File, path::Path};
fn absolute_anchor(anchor: &Path) -> Result<std::borrow::Cow<'_, Path>> {
    if !anchor.is_absolute()
        || anchor
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        Ok(std::borrow::Cow::Owned(anchor.canonicalize()?))
    } else {
        Ok(std::borrow::Cow::Borrowed(anchor))
    }
}

pub(crate) fn descriptor(anchor: &Path, skill: &Path) -> Result<File> {
    platform::open_file(
        &absolute_anchor(anchor)?,
        skill,
        std::ffi::OsStr::new("SKILL.md"),
    )
}

pub(crate) fn resource(anchor: &Path, path: &Path) -> Result<File> {
    platform::open_file(
        &absolute_anchor(anchor)?,
        path.parent().context("Missing resource parent")?,
        path.file_name().context("Missing resource file")?,
    )
}
pub(crate) fn read(root: &Path, path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    const MAX_FILE: u64 = 8 << 20;
    let file = resource(root, path)?;
    anyhow::ensure!(file.metadata()?.len() <= MAX_FILE, "Resource exceeds 8 MiB");
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() as u64 <= MAX_FILE, "Resource exceeds 8 MiB");
    Ok(bytes)
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    File,
    Directory,
    Other,
}
pub(super) fn entries(anchor: &Path, relative: &Path) -> Result<Vec<(String, Kind)>> {
    platform::entries(&absolute_anchor(anchor)?, relative)
}
#[cfg(unix)]
mod platform {
    use anyhow::{Result, ensure};
    use rustix::fs::{Mode, OFlags, open, openat};
    use std::{fs::File, path::Path};
    fn directory(anchor: &Path, relative: &Path) -> Result<rustix::fd::OwnedFd> {
        let dir = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        ensure!(anchor.is_absolute(), "Skill root must be absolute");
        let mut fd = open("/", dir, Mode::empty())?;
        for element in anchor.components().skip(1).chain(relative.components()) {
            let std::path::Component::Normal(name) = element else {
                anyhow::bail!("Invalid skill path")
            };
            fd = openat(&fd, name, dir, Mode::empty())?;
        }
        Ok(fd)
    }
    pub(super) fn entries(anchor: &Path, relative: &Path) -> Result<Vec<(String, super::Kind)>> {
        use rustix::fs::{Dir, FileType};
        let dir = directory(anchor, relative)?;
        let mut entries = Vec::new();
        for e in Dir::read_from(dir)? {
            let e = e?;
            let name = e.file_name().to_str()?;
            if matches!(name, "." | "..") {
                continue;
            }
            let kind = match e.file_type() {
                FileType::RegularFile => super::Kind::File,
                FileType::Directory => super::Kind::Directory,
                _ => super::Kind::Other,
            };
            entries.push((name.to_owned(), kind));
        }
        Ok(entries)
    }
    pub(super) fn open_file(
        anchor: &Path,
        relative: &Path,
        leaf: &std::ffi::OsStr,
    ) -> Result<File> {
        let fd = directory(anchor, relative)?;
        let file = File::from(openat(
            fd,
            leaf,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        ensure!(file.metadata()?.is_file(), "Invalid descriptor type");
        Ok(file)
    }
}

#[cfg(windows)]
mod platform {
    use anyhow::{Result, ensure};
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::{fs::File, path::Path};
    fn directory(anchor: &Path, relative: &Path) -> Result<(std::path::PathBuf, Vec<File>)> {
        ensure!(anchor.is_absolute(), "Skill root must be absolute");
        let mut components = anchor.components();
        let mut path = std::path::PathBuf::from(
            components
                .next()
                .ok_or_else(|| anyhow::anyhow!("Missing volume prefix"))?
                .as_os_str(),
        );
        if let Some(std::path::Component::RootDir) = components.clone().next() {
            path.push(components.next().expect("checked root").as_os_str());
        }
        let mut handles = Vec::new();
        for part in std::iter::once(None).chain(components.chain(relative.components()).map(Some)) {
            if let Some(component) = part {
                let std::path::Component::Normal(name) = component else {
                    anyhow::bail!("Invalid skill path");
                };
                path.push(name);
            }
            let dir = File::options()
                .read(true)
                .share_mode(3)
                .custom_flags(0x02000000 | 0x00200000)
                .open(&path)?;
            let meta = dir.metadata()?;
            ensure!(
                meta.is_dir() && meta.file_attributes() & 0x400 == 0,
                "Invalid skill directory"
            );
            handles.push(dir);
        }
        Ok((path, handles))
    }
    pub(super) fn entries(anchor: &Path, relative: &Path) -> Result<Vec<(String, super::Kind)>> {
        use anyhow::Context;
        let (path, _guards) = directory(anchor, relative)?;
        let mut result = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            let m = std::fs::symlink_metadata(entry.path())?;
            let kind = if m.file_attributes() & 0x400 != 0 {
                super::Kind::Other
            } else if m.is_file() {
                super::Kind::File
            } else if m.is_dir() {
                super::Kind::Directory
            } else {
                super::Kind::Other
            };
            result.push((
                entry
                    .file_name()
                    .into_string()
                    .ok()
                    .context("Invalid resource name")?,
                kind,
            ));
        }
        Ok(result)
    }
    pub(super) fn open_file(
        anchor: &Path,
        relative: &Path,
        leaf: &std::ffi::OsStr,
    ) -> Result<File> {
        let (path, _guards) = directory(anchor, relative)?;
        let file = File::options()
            .read(true)
            .share_mode(3)
            .custom_flags(0x00200000)
            .open(path.join(leaf))?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.file_attributes() & 0x400 == 0,
            "Invalid descriptor type"
        );
        Ok(file)
    }
}
