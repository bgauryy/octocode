//! Confined `.tinyplugin` (`USTAR` `.tar.gz`), `.zip`, and directory unpacking.

use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use flate2::read::GzDecoder;

pub(super) const MAX_UNPACKED_BYTES: u64 = 80 << 20;
const MAX_ARCHIVE_FILES: usize = 256;

pub(super) fn locate_manifest_root(unpacked: &Path) -> Result<PathBuf> {
    if unpacked.join("plugin.toml").is_file() {
        return Ok(unpacked.to_path_buf());
    }
    let mut subdirs = Vec::new();
    for entry in std::fs::read_dir(unpacked)? {
        let entry = entry?;
        if entry.path().is_dir() {
            subdirs.push(entry.path());
        }
    }
    if subdirs.len() == 1 && subdirs[0].join("plugin.toml").is_file() {
        return Ok(subdirs.remove(0));
    }
    bail!("package does not contain `plugin.toml` at root")
}

fn sanitize_archive_rel(raw: &str) -> Result<PathBuf> {
    let mut clean = PathBuf::new();
    for comp in Path::new(raw).components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("archive entry `{raw}` escapes package directory")
            }
        }
    }
    if clean.as_os_str().is_empty() {
        bail!("empty archive entry path");
    }
    Ok(clean)
}

pub(super) fn unpack_archive(archive: &Path, dest: &Path) -> Result<()> {
    let is_zip = archive
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
    if is_zip {
        unpack_zip(archive, dest)
    } else {
        unpack_tar_gz(archive, dest)
    }
}

fn unpack_zip(archive: &Path, dest: &Path) -> Result<()> {
    let file = std::fs::File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file).context("invalid `.zip` archive")?;
    if zip.len() > MAX_ARCHIVE_FILES {
        bail!("archive has too many entries (max {MAX_ARCHIVE_FILES})");
    }
    let mut total = 0u64;
    for idx in 0..zip.len() {
        let mut entry = zip.by_index(idx)?;
        // zip 9: an entry's name is fallible (it may not decode).
        let name = entry.name()?.into_owned();
        if entry.is_symlink() {
            bail!("archive contains forbidden symlink `{name}`");
        }
        let rel = sanitize_archive_rel(&name)?;
        let out_path = dest.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut bytes = Vec::new();
        (&mut entry)
            .take(MAX_UNPACKED_BYTES + 1)
            .read_to_end(&mut bytes)?;
        total = total.saturating_add(bytes.len() as u64);
        if total > MAX_UNPACKED_BYTES {
            bail!("unpacked archive exceeds {MAX_UNPACKED_BYTES} bytes");
        }
        std::fs::write(&out_path, &bytes)?;
    }
    Ok(())
}

/// Safe pure-Rust `USTAR` `.tar.gz` / `.tinyplugin` unpacker (rejects symlinks, hardlinks, devices, and `..`).
fn unpack_tar_gz(archive: &Path, dest: &Path) -> Result<()> {
    let raw = std::fs::read(archive)?;
    let mut gz = GzDecoder::new(raw.as_slice());
    let mut tar_bytes = Vec::new();
    (&mut gz)
        .take(MAX_UNPACKED_BYTES + 512 * 1024)
        .read_to_end(&mut tar_bytes)
        .context("could not gunzip `.tinyplugin` / `.tar.gz` archive")?;

    let mut offset = 0usize;
    let mut files = 0usize;
    let mut total = 0u64;
    let mut pax_path: Option<String> = None;

    while offset + 512 <= tar_bytes.len() {
        let header = &tar_bytes[offset..offset + 512];
        offset += 512;
        if header.iter().all(|b| *b == 0) {
            break;
        }
        let size = parse_tar_octal(&header[124..136])?;
        let typeflag = header[156];
        let data_end = offset
            .checked_add(usize::try_from(size).context("tar entry too large")?)
            .ok_or_else(|| anyhow!("tar entry overflow"))?;
        if data_end > tar_bytes.len() {
            bail!("truncated tar archive");
        }
        let content = &tar_bytes[offset..data_end];
        let padded = size.div_ceil(512) * 512;
        offset = offset.saturating_add(usize::try_from(padded).unwrap_or(usize::MAX));

        if let Some(handled) = consume_tar_meta_header(typeflag, content, &mut pax_path)
            && handled
        {
            continue;
        }

        let raw_name = resolve_tar_entry_name(header, &mut pax_path)?;
        extract_tar_member(
            typeflag, &raw_name, content, size, dest, &mut files, &mut total,
        )?;
    }
    Ok(())
}

fn consume_tar_meta_header(
    typeflag: u8,
    content: &[u8],
    pax_path: &mut Option<String>,
) -> Option<bool> {
    match typeflag {
        b'g' => Some(true),
        b'L' => {
            let s = std::str::from_utf8(content)
                .unwrap_or("")
                .trim_end_matches('\0');
            *pax_path = Some(s.to_owned());
            Some(true)
        }
        b'x' => {
            if let Ok(text) = std::str::from_utf8(content) {
                for line in text.lines() {
                    if let Some((_, kv)) = line.split_once(' ')
                        && let Some(p) = kv.strip_prefix("path=")
                    {
                        *pax_path = Some(p.to_owned());
                    }
                }
            }
            Some(true)
        }
        _ => None,
    }
}

fn resolve_tar_entry_name(header: &[u8], pax_path: &mut Option<String>) -> Result<String> {
    if let Some(p) = pax_path.take() {
        return Ok(p);
    }
    let name = nul_trimmed_utf8(&header[0..100])?;
    let prefix = nul_trimmed_utf8(&header[345..500])?;
    if prefix.is_empty() {
        Ok(name.to_owned())
    } else {
        Ok(format!("{prefix}/{name}"))
    }
}

fn extract_tar_member(
    typeflag: u8,
    raw_name: &str,
    content: &[u8],
    size: u64,
    dest: &Path,
    files: &mut usize,
    total: &mut u64,
) -> Result<()> {
    match typeflag {
        b'5' => {
            let rel = sanitize_archive_rel(raw_name)?;
            std::fs::create_dir_all(dest.join(rel))?;
        }
        0 | b'0' => {
            *files += 1;
            if *files > MAX_ARCHIVE_FILES {
                bail!("archive has too many files (max {MAX_ARCHIVE_FILES})");
            }
            let rel = sanitize_archive_rel(raw_name)?;
            let out_path = dest.join(rel);
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            *total = total.saturating_add(size);
            if *total > MAX_UNPACKED_BYTES {
                bail!("unpacked archive exceeds {MAX_UNPACKED_BYTES} bytes");
            }
            std::fs::write(&out_path, content)?;
        }
        b'1' | b'2' => {
            bail!("archive contains forbidden link entry `{raw_name}`");
        }
        _ => {}
    }
    Ok(())
}

fn nul_trimmed_utf8(bytes: &[u8]) -> Result<&str> {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end]).context("non-UTF-8 path in tar header")
}

fn parse_tar_octal(bytes: &[u8]) -> Result<u64> {
    let s = nul_trimmed_utf8(bytes)?.trim();
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8).with_context(|| format!("invalid octal size `{s}` in tar header"))
}

pub(super) fn copy_dir_contained(src: &Path, dst: &Path) -> Result<()> {
    const SKIP: &[&str] = &["target", "src", ".git", "node_modules"];
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let name_os = entry.file_name();
        let Some(name) = name_os.to_str() else {
            bail!("non-UTF-8 entry in {}", src.display());
        };
        if SKIP.contains(&name)
            || matches!(
                name,
                "Cargo.toml" | "Cargo.lock" | ".DS_Store" | ".install.toml"
            )
        {
            continue;
        }
        let full = entry.path();
        let meta = std::fs::symlink_metadata(&full)?;
        if meta.file_type().is_symlink() {
            bail!("plugin folder contains forbidden symlink `{name}`");
        }
        let out = dst.join(name);
        if meta.is_dir() {
            copy_dir_contained(&full, &out)?;
        } else if meta.is_file() {
            std::fs::copy(&full, &out)?;
        }
    }
    Ok(())
}

/// Walks `root` confirming zero symlinks exist and returns total byte count.
pub fn verify_contained_tree(root: &Path) -> Result<u64> {
    let mut total = 0u64;
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            bail!("package contains symlink `{}`", path.display());
        }
        if meta.is_dir() {
            total = total.saturating_add(verify_contained_tree(&path)?);
        } else if meta.is_file() {
            total = total.saturating_add(meta.len());
        }
    }
    Ok(total)
}
