//! Confined `.tinyplugin` (`USTAR` `.tar.gz`), `.zip`, and directory unpacking.
//!
//! Streams compressed entries directly to disk with bounded `Read::take` copies so unpacking a
//! large plugin archive never buffers the whole archive or decompressed tarball in memory.

use std::io::{BufReader, BufWriter, Read, Write as _};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use flate2::read::GzDecoder;

pub(super) const MAX_UNPACKED_BYTES: u64 = 80 << 20;
const MAX_ARCHIVE_FILES: usize = 256;
const MAX_META_HEADER_BYTES: u64 = 64 * 1024;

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
    let is_zip = sniff_is_zip(archive).unwrap_or_else(|| {
        archive
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    });
    if is_zip {
        unpack_zip(archive, dest)
    } else {
        unpack_tar_gz(archive, dest)
    }
}

fn sniff_is_zip(archive: &Path) -> Option<bool> {
    let mut f = std::fs::File::open(archive).ok()?;
    let mut magic = [0u8; 4];
    let n = f.read(&mut magic).ok()?;
    if n >= 4 && magic[0] == b'P' && magic[1] == b'K' && matches!(magic[2], 3 | 5 | 7) {
        return Some(true);
    }
    if n >= 2 && magic[0] == 0x1f && magic[1] == 0x8b {
        return Some(false);
    }
    None
}

fn unpack_zip(archive: &Path, dest: &Path) -> Result<()> {
    let file = std::fs::File::open(archive)?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).context("invalid `.zip` archive")?;
    if zip.len() > MAX_ARCHIVE_FILES {
        bail!("archive has too many entries (max {MAX_ARCHIVE_FILES})");
    }
    let mut total = 0u64;
    for idx in 0..zip.len() {
        let mut entry = zip.by_index(idx)?;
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
        let budget_left = MAX_UNPACKED_BYTES.saturating_sub(total);
        let mut out = BufWriter::new(std::fs::File::create(&out_path)?);
        let copied = std::io::copy(&mut (&mut entry).take(budget_left + 1), &mut out)?;
        total = total.saturating_add(copied);
        if total > MAX_UNPACKED_BYTES {
            drop(out);
            let _ = std::fs::remove_file(&out_path);
            bail!("unpacked archive exceeds {MAX_UNPACKED_BYTES} bytes");
        }
        out.flush()?;
    }
    Ok(())
}

/// Safe streaming pure-Rust `USTAR` `.tar.gz` / `.tinyplugin` unpacker (rejects symlinks,
/// hardlinks, devices, and `..`).
fn unpack_tar_gz(archive: &Path, dest: &Path) -> Result<()> {
    let file = std::fs::File::open(archive)?;
    let mut gz = GzDecoder::new(BufReader::new(file));
    let mut header = [0u8; 512];
    let mut files = 0usize;
    let mut total = 0u64;
    let mut pax_path: Option<String> = None;

    while read_header_or_eof(&mut gz, &mut header)
        .context("could not gunzip `.tinyplugin` / `.tar.gz` archive")?
    {
        if header.iter().all(|&b| b == 0) {
            break;
        }
        let size = parse_tar_octal(&header[124..136])?;
        let typeflag = header[156];
        let pad = (512 - (size % 512)) % 512;

        if matches!(typeflag, b'g' | b'L' | b'x') {
            if size > MAX_META_HEADER_BYTES {
                bail!("tar metadata header exceeds {MAX_META_HEADER_BYTES} bytes");
            }
            let mut meta_buf = vec![0u8; usize::try_from(size).unwrap_or(0)];
            gz.read_exact(&mut meta_buf)
                .context("truncated tar metadata entry")?;
            skip_exact(&mut gz, pad)?;
            consume_tar_meta_header(typeflag, &meta_buf, &mut pax_path);
            continue;
        }

        let raw_name = resolve_tar_entry_name(&header, &mut pax_path)?;
        stream_tar_member(
            &mut gz, typeflag, &raw_name, size, pad, dest, &mut files, &mut total,
        )?;
    }
    Ok(())
}

fn read_header_or_eof(r: &mut impl Read, buf: &mut [u8; 512]) -> std::io::Result<bool> {
    let mut read = 0usize;
    while read < 512 {
        let n = r.read(&mut buf[read..])?;
        if n == 0 {
            if read == 0 {
                return Ok(false);
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "truncated tar header",
            ));
        }
        read += n;
    }
    Ok(true)
}

fn skip_exact(r: &mut impl Read, mut count: u64) -> Result<()> {
    let mut scratch = [0u8; 512];
    while count > 0 {
        let step = usize::try_from(count.min(512)).unwrap_or(512);
        r.read_exact(&mut scratch[..step])
            .context("truncated tar archive")?;
        count -= step as u64;
    }
    Ok(())
}

fn consume_tar_meta_header(typeflag: u8, content: &[u8], pax_path: &mut Option<String>) {
    match typeflag {
        b'L' => {
            let s = std::str::from_utf8(content)
                .unwrap_or("")
                .trim_end_matches('\0');
            *pax_path = Some(s.to_owned());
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
        }
        _ => {}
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

#[expect(
    clippy::too_many_arguments,
    reason = "tar entry stream carries size, block padding, destination and running caps"
)]
fn stream_tar_member(
    gz: &mut impl Read,
    typeflag: u8,
    raw_name: &str,
    size: u64,
    pad: u64,
    dest: &Path,
    files: &mut usize,
    total: &mut u64,
) -> Result<()> {
    match typeflag {
        b'5' => {
            let rel = sanitize_archive_rel(raw_name)?;
            std::fs::create_dir_all(dest.join(rel))?;
            skip_exact(gz, size.saturating_add(pad))?;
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
            let mut out = BufWriter::new(std::fs::File::create(&out_path)?);
            let copied =
                std::io::copy(&mut gz.take(size), &mut out).context("truncated tar archive")?;
            if copied != size {
                drop(out);
                let _ = std::fs::remove_file(&out_path);
                bail!("truncated tar archive");
            }
            out.flush()?;
            skip_exact(gz, pad)?;
        }
        b'1' | b'2' => {
            bail!("archive contains forbidden link entry `{raw_name}`");
        }
        _ => {
            skip_exact(gz, size.saturating_add(pad))?;
        }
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
