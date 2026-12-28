use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{LazyLock, OnceLock},
};

#[derive(Debug)]
pub(super) struct EmbeddedFile {
    pub path: &'static str,
    pub blob_index: usize,
    pub raw_len: u64,
    pub executable: bool,
}

impl EmbeddedFile {
    pub(super) fn inflate(&self) -> io::Result<Vec<u8>> {
        let Some(&compressed) = BLOBS.get(self.blob_index) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "embedded skill blob index out of bounds",
            ));
        };
        let capacity = usize::try_from(self.raw_len).unwrap_or(0);
        let mut out = Vec::with_capacity(capacity);
        let mut decoder = flate2::read::DeflateDecoder::new(compressed);
        io::Read::read_to_end(&mut decoder, &mut out)?;
        if u64::try_from(out.len()).ok() != Some(self.raw_len) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "embedded skill blob inflated length mismatch",
            ));
        }
        Ok(out)
    }
}

#[derive(Debug)]
pub(super) struct EmbeddedSkill {
    pub name: &'static str,
    pub instructions_blob: usize,
    /// Decoded from the one-line JSON string in the frontmatter when the bundle is generated.
    pub description: &'static str,
    pub files: &'static [EmbeddedFile],
}

include!(concat!(env!("OUT_DIR"), "/skills.rs"));

static INSTRUCTIONS_CACHE: LazyLock<Vec<OnceLock<String>>> =
    LazyLock::new(|| (0..BLOBS.len()).map(|_| OnceLock::new()).collect());

fn inflate_blob_utf8(blob_index: usize) -> String {
    let Some(&compressed) = BLOBS.get(blob_index) else {
        return String::new();
    };
    let mut out = Vec::new();
    let mut decoder = flate2::read::DeflateDecoder::new(compressed);
    if io::Read::read_to_end(&mut decoder, &mut out).is_err() {
        return String::new();
    }
    String::from_utf8(out).unwrap_or_default()
}

impl EmbeddedSkill {
    pub(super) fn text(&self) -> &'static str {
        INSTRUCTIONS_CACHE
            .get(self.instructions_blob)
            .map_or("", |slot| {
                slot.get_or_init(|| inflate_blob_utf8(self.instructions_blob))
                    .as_str()
            })
    }

    pub(super) fn matches(&self, destination: &Path) -> bool {
        self.compare(destination, false).unwrap_or(false)
    }

    pub(super) fn freshness(&self, destination: &Path) -> Option<&'static str> {
        self.compare(destination, true)
            .ok()
            .map(|equal| if equal { "fresh" } else { "stale" })
    }

    fn compare(&self, destination: &Path, freshness: bool) -> io::Result<bool> {
        fn entries(
            root: &Path,
            path: &Path,
            freshness: bool,
            found: &mut BTreeMap<String, u64>,
            ancestors: &mut BTreeSet<PathBuf>,
        ) -> io::Result<()> {
            let real = path.canonicalize()?;
            if !ancestors.insert(real.clone()) {
                return Err(io::Error::other("skill directory link cycle"));
            }
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                if freshness && entry.file_name() == ".DS_Store" {
                    continue;
                }
                let metadata = if freshness {
                    fs::metadata(entry.path())?
                } else {
                    fs::symlink_metadata(entry.path())?
                };
                let relative = octocode_engine::text::slash_path(
                    entry.path().strip_prefix(root).map_err(io::Error::other)?,
                );
                if metadata.is_dir() {
                    if !freshness {
                        found.insert(format!("{relative}/"), 0);
                    }
                    entries(root, &entry.path(), freshness, found, ancestors)?;
                } else if metadata.is_file() {
                    found.insert(relative, metadata.len());
                } else {
                    return Err(io::Error::other("unexpected link or special file"));
                }
            }
            ancestors.remove(&real);
            Ok(())
        }
        if !freshness && !fs::symlink_metadata(destination)?.is_dir() {
            return Ok(false);
        }
        let mut found = BTreeMap::new();
        entries(
            destination,
            destination,
            freshness,
            &mut found,
            &mut BTreeSet::new(),
        )?;
        let mut expected = BTreeMap::new();
        for file in self.files {
            expected.insert(file.path.to_owned(), file.raw_len);
            if !freshness {
                let mut parent = Path::new(file.path).parent();
                while let Some(path) = parent.filter(|path| !path.as_os_str().is_empty()) {
                    expected.insert(format!("{}/", octocode_engine::text::slash_path(path)), 0);
                    parent = path.parent();
                }
            }
        }
        if found != expected {
            return Ok(false);
        }
        for file in self.files {
            let path = destination.join(file.path);
            let meta = if freshness {
                fs::metadata(&path)?
            } else {
                fs::symlink_metadata(&path)?
            };
            if meta.len() != file.raw_len {
                return Ok(false);
            }
            let expected_bytes = file.inflate()?;
            if octocode_io::read::read_file_limited(&path, file.raw_len)?.as_deref()
                != Some(expected_bytes.as_slice())
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn write(&self, destination: &Path) -> io::Result<()> {
        for file in self.files {
            let path = destination.join(file.path);
            fs::create_dir_all(
                path.parent()
                    .ok_or_else(|| io::Error::other("file has no parent"))?,
            )?;
            let bytes = file.inflate()?;
            octocode_io::atomic::write_atomic_mode(
                &path,
                &bytes,
                if file.executable { 0o700 } else { 0o600 },
                false,
            )?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(
                    path,
                    fs::Permissions::from_mode(if file.executable { 0o755 } else { 0o644 }),
                )?;
            }
        }
        Ok(())
    }
}

pub(super) fn valid_name(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// The frontmatter `name`, read from its single `name:` line without a YAML parser.
///
/// The Agent Skills spec limits names to a plain token, so the value is either bare or in double
/// quotes. Any other form (block scalar, single quotes, trailing comment) asks for a name override.
pub(super) fn declared_name(text: &str) -> Result<String, String> {
    let mut lines = text.lines();
    if lines.next() != Some("---") {
        return Err("SKILL.md must begin with a --- frontmatter block".into());
    }
    let mut names = Vec::new();
    let mut closed = false;
    for line in lines {
        if line == "---" {
            closed = true;
            break;
        }
        if let Some(value) = line.strip_prefix("name:") {
            names.push(value.trim());
        }
    }
    if !closed {
        return Err("SKILL.md frontmatter is not closed".into());
    }
    let [value] = names.as_slice() else {
        return Err(NAME_FORM.into());
    };
    let name = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(value);
    if valid_name(name) {
        Ok(name.into())
    } else {
        Err(NAME_FORM.into())
    }
}

const NAME_FORM: &str = "SKILL.md needs one `name: token` line (bare or double-quoted letters, digits, `.`, `_`, `-`); provide a name override to install it";

#[cfg(test)]
mod tests;
