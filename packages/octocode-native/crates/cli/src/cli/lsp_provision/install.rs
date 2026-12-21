use super::Failure;
use octocode_contract_types::ErrorCode;
use octocode_lsp::managed::{
    ArchiveKind, AssetIdentity, ManifestAsset, cache_marker, cached_server_bin_path, marker_path,
};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Largest decompressed binary accepted; past it the archive is refused.
pub(super) const MAX_EXTRACTED_BYTES: u64 = 512 * 1024 * 1024;
/// Suffix of the file a download is spooled into, beside the binary it becomes.
pub(super) const SPOOL_SUFFIX: &str = "download";

/// Check the spooled download of `name` against the locked digest, then
/// extract the executable from it straight into the cache. The download is
/// read from disk twice and never held in memory.
pub(super) fn verify_and_install(
    name: &str,
    asset: &ManifestAsset,
    download: &Path,
    bin_path: &Path,
    identity: &AssetIdentity,
    limit: u64,
) -> Result<(), Failure> {
    let read_error = |e: std::io::Error| {
        Failure::new(
            ErrorCode::FileAccessFailed,
            format!("Reading the download failed: {e}"),
        )
    };
    let mut file = std::fs::File::open(download).map_err(read_error)?;
    let (_, actual) =
        octocode_engine::digest::copy_hashed(&mut file, std::io::sink()).map_err(read_error)?;
    if actual != identity.sha256 {
        return Err(Failure::new(
            ErrorCode::SecurityValidationFailed,
            format!(
                "Checksum mismatch for {name}: the downloaded {} is corrupted or substituted (the lock has sha256 {}, the bytes hash to {actual}).",
                identity.asset, identity.sha256
            ),
        ));
    }
    file.rewind().map_err(read_error)?;
    let file = BufReader::new(file);
    match asset.archive {
        ArchiveKind::Gz => install_binary(
            bin_path,
            flate2::read::GzDecoder::new(file),
            limit,
            identity,
        ),
        ArchiveKind::Zip => {
            let target = asset.bin_path.as_deref().ok_or_else(|| {
                Failure::new(
                    ErrorCode::ExecutionFailed,
                    "zip asset is missing binPath in manifest",
                )
            })?;
            extract_zip_entry(file, target, bin_path, limit, identity)
        }
    }
}

/// Metadata for a single entry located in a ZIP central directory.
struct ZipEntry {
    method: u16,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    local_offset: u64,
}

fn zip_corrupt(reason: impl std::fmt::Display) -> Failure {
    Failure::new(
        ErrorCode::ExecutionFailed,
        format!("Downloaded zip archive is corrupt: {reason}"),
    )
}

fn le_u16(bytes: &[u8]) -> Result<u16, Failure> {
    let arr: [u8; 2] = bytes.try_into().map_err(|_| zip_corrupt("truncated u16"))?;
    Ok(u16::from_le_bytes(arr))
}

fn le_u32(bytes: &[u8]) -> Result<u32, Failure> {
    let arr: [u8; 4] = bytes.try_into().map_err(|_| zip_corrupt("truncated u32"))?;
    Ok(u32::from_le_bytes(arr))
}

fn le_u64(bytes: &[u8]) -> Result<u64, Failure> {
    let arr: [u8; 8] = bytes.try_into().map_err(|_| zip_corrupt("truncated u64"))?;
    Ok(u64::from_le_bytes(arr))
}

/// Locate the End of Central Directory (and ZIP64 EOCD when markers are set)
/// and return `(entry_count, cd_offset, cd_size)`.
fn locate_central_directory<R: Read + Seek>(reader: &mut R) -> Result<(u64, u64, u64), Failure> {
    const EOCD_LEN: u64 = 22;
    const MAX_TAIL: u64 = EOCD_LEN + 65_535;
    let file_len = reader.seek(SeekFrom::End(0)).map_err(zip_corrupt)?;
    if file_len < EOCD_LEN {
        return Err(zip_corrupt("archive shorter than EOCD"));
    }
    let tail_len = file_len.min(MAX_TAIL);
    let tail_start = file_len - tail_len;
    reader
        .seek(SeekFrom::Start(tail_start))
        .map_err(zip_corrupt)?;
    let tail_usize = usize::try_from(tail_len).map_err(|_| zip_corrupt("tail size overflow"))?;
    let mut tail = vec![0_u8; tail_usize];
    reader.read_exact(&mut tail).map_err(zip_corrupt)?;

    let eocd_pos = (0..=tail.len() - 22).rev().find(|&pos| {
        tail[pos..pos + 4] == [0x50, 0x4b, 0x05, 0x06]
            && usize::from(u16::from_le_bytes([tail[pos + 20], tail[pos + 21]]))
                == tail.len() - (pos + 22)
    });
    let Some(pos) = eocd_pos else {
        return Err(zip_corrupt("missing end of central directory"));
    };
    let entries_u16 = le_u16(&tail[pos + 10..pos + 12])?;
    let cd_size_u32 = le_u32(&tail[pos + 12..pos + 16])?;
    let cd_offset_u32 = le_u32(&tail[pos + 16..pos + 20])?;

    if entries_u16 == u16::MAX || cd_size_u32 == u32::MAX || cd_offset_u32 == u32::MAX {
        let eocd_abs = tail_start
            .checked_add(u64::try_from(pos).map_err(|_| zip_corrupt("offset overflow"))?)
            .ok_or_else(|| zip_corrupt("EOCD offset overflow"))?;
        let loc_offset = eocd_abs
            .checked_sub(20)
            .ok_or_else(|| zip_corrupt("missing ZIP64 EOCD locator"))?;
        reader
            .seek(SeekFrom::Start(loc_offset))
            .map_err(zip_corrupt)?;
        let mut loc = [0_u8; 20];
        reader.read_exact(&mut loc).map_err(zip_corrupt)?;
        if loc[0..4] != [0x50, 0x4b, 0x06, 0x07] {
            return Err(zip_corrupt("invalid ZIP64 EOCD locator signature"));
        }
        let z64_offset = le_u64(&loc[8..16])?;
        reader
            .seek(SeekFrom::Start(z64_offset))
            .map_err(zip_corrupt)?;
        let mut z64 = [0_u8; 56];
        reader.read_exact(&mut z64).map_err(zip_corrupt)?;
        if z64[0..4] != [0x50, 0x4b, 0x06, 0x06] {
            return Err(zip_corrupt("invalid ZIP64 EOCD signature"));
        }
        let entries = le_u64(&z64[32..40])?;
        let cd_size = le_u64(&z64[40..48])?;
        let cd_offset = le_u64(&z64[48..56])?;
        if cd_offset
            .checked_add(cd_size)
            .is_none_or(|end| end > file_len)
        {
            return Err(zip_corrupt("ZIP64 central directory exceeds file length"));
        }
        return Ok((entries, cd_offset, cd_size));
    }

    let cd_offset = u64::from(cd_offset_u32);
    let cd_size = u64::from(cd_size_u32);
    if cd_offset
        .checked_add(cd_size)
        .is_none_or(|end| end > file_len)
    {
        return Err(zip_corrupt("central directory exceeds file length"));
    }
    Ok((u64::from(entries_u16), cd_offset, cd_size))
}

/// Parse ZIP64 extra field (`0x0001`) if any 32-bit field holds `u32::MAX`.
fn apply_zip64_extra(
    extra: &[u8],
    uncomp_size: &mut u64,
    comp_size: &mut u64,
    local_offset: &mut u64,
) -> Result<(), Failure> {
    let mut cursor = 0;
    while cursor + 4 <= extra.len() {
        let header_id = le_u16(&extra[cursor..cursor + 2])?;
        let data_len = usize::from(le_u16(&extra[cursor + 2..cursor + 4])?);
        cursor += 4;
        if cursor + data_len > extra.len() {
            return Err(zip_corrupt("truncated extra field"));
        }
        if header_id == 0x0001 {
            let mut field = &extra[cursor..cursor + data_len];
            if *uncomp_size == u64::from(u32::MAX) {
                if field.len() < 8 {
                    return Err(zip_corrupt("truncated ZIP64 uncompressed size"));
                }
                *uncomp_size = le_u64(&field[..8])?;
                field = &field[8..];
            }
            if *comp_size == u64::from(u32::MAX) {
                if field.len() < 8 {
                    return Err(zip_corrupt("truncated ZIP64 compressed size"));
                }
                *comp_size = le_u64(&field[..8])?;
                field = &field[8..];
            }
            if *local_offset == u64::from(u32::MAX) {
                if field.len() < 8 {
                    return Err(zip_corrupt("truncated ZIP64 local header offset"));
                }
                *local_offset = le_u64(&field[..8])?;
            }
            return Ok(());
        }
        cursor += data_len;
    }
    Ok(())
}

/// Walk the ZIP central directory and return the first entry matching `target`.
fn find_zip_entry<R: Read + Seek>(
    reader: &mut R,
    target: &str,
) -> Result<Option<ZipEntry>, Failure> {
    let (entries, cd_offset, _cd_size) = locate_central_directory(reader)?;
    reader
        .seek(SeekFrom::Start(cd_offset))
        .map_err(zip_corrupt)?;
    let normalized_target = strip_lead(target);
    let mut header = [0_u8; 46];
    for _ in 0..entries {
        reader.read_exact(&mut header).map_err(zip_corrupt)?;
        if header[0..4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err(zip_corrupt("invalid central directory header signature"));
        }
        let method = le_u16(&header[10..12])?;
        let crc32 = le_u32(&header[16..20])?;
        let mut comp_size = u64::from(le_u32(&header[20..24])?);
        let mut uncomp_size = u64::from(le_u32(&header[24..28])?);
        let name_len = usize::from(le_u16(&header[28..30])?);
        let extra_len = usize::from(le_u16(&header[30..32])?);
        let comment_len = le_u16(&header[32..34])?;
        let mut local_offset = u64::from(le_u32(&header[42..46])?);

        let mut name_bytes = vec![0_u8; name_len];
        reader.read_exact(&mut name_bytes).map_err(zip_corrupt)?;
        let mut extra_bytes = vec![0_u8; extra_len];
        reader.read_exact(&mut extra_bytes).map_err(zip_corrupt)?;
        if comment_len > 0 {
            reader
                .seek(SeekFrom::Current(i64::from(comment_len)))
                .map_err(zip_corrupt)?;
        }

        // An entry name that does not decode cannot equal the UTF-8 target.
        if std::str::from_utf8(&name_bytes).is_ok_and(|name| strip_lead(name) == normalized_target)
        {
            if uncomp_size == u64::from(u32::MAX)
                || comp_size == u64::from(u32::MAX)
                || local_offset == u64::from(u32::MAX)
            {
                apply_zip64_extra(
                    &extra_bytes,
                    &mut uncomp_size,
                    &mut comp_size,
                    &mut local_offset,
                )?;
            }
            return Ok(Some(ZipEntry {
                method,
                crc32,
                comp_size,
                uncomp_size,
                local_offset,
            }));
        }
    }
    Ok(None)
}

/// Reader that verifies CRC-32 and uncompressed byte count at EOF.
struct CrcCheckedReader<R> {
    inner: R,
    hasher: crc32fast::Hasher,
    expected_crc: u32,
    expected_size: u64,
    read_bytes: u64,
    verified: bool,
}

impl<R> CrcCheckedReader<R> {
    fn new(inner: R, expected_crc: u32, expected_size: u64) -> Self {
        Self {
            inner,
            hasher: crc32fast::Hasher::new(),
            expected_crc,
            expected_size,
            read_bytes: 0,
            verified: false,
        }
    }
}

impl<R: Read> Read for CrcCheckedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buf)?;
        if count == 0 {
            if !self.verified {
                self.verified = true;
                let actual_crc = std::mem::take(&mut self.hasher).finalize();
                if actual_crc != self.expected_crc || self.read_bytes != self.expected_size {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "corrupt zip entry: CRC/size mismatch",
                    ));
                }
            }
            return Ok(0);
        }
        self.hasher.update(&buf[..count]);
        self.read_bytes = self
            .read_bytes
            .saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
        Ok(count)
    }
}

fn extract_zip_entry<R: Read + Seek>(
    mut reader: R,
    target: &str,
    bin_path: &Path,
    limit: u64,
    identity: &AssetIdentity,
) -> Result<(), Failure> {
    let entry = find_zip_entry(&mut reader, target)?.ok_or_else(|| {
        Failure::new(
            ErrorCode::ExecutionFailed,
            format!(
                "Could not find '{target}' in zip archive - try installing via your package manager."
            ),
        )
    })?;
    reader
        .seek(SeekFrom::Start(entry.local_offset))
        .map_err(zip_corrupt)?;
    let mut local = [0_u8; 30];
    reader.read_exact(&mut local).map_err(zip_corrupt)?;
    if local[0..4] != [0x50, 0x4b, 0x03, 0x04] {
        return Err(zip_corrupt("invalid local file header signature"));
    }
    let lfh_name_len = u64::from(le_u16(&local[26..28])?);
    let lfh_extra_len = u64::from(le_u16(&local[28..30])?);
    let data_offset = entry
        .local_offset
        .checked_add(30)
        .and_then(|o| o.checked_add(lfh_name_len))
        .and_then(|o| o.checked_add(lfh_extra_len))
        .ok_or_else(|| zip_corrupt("local file data offset overflow"))?;
    reader
        .seek(SeekFrom::Start(data_offset))
        .map_err(zip_corrupt)?;
    let limited = reader.take(entry.comp_size);
    match entry.method {
        0 => install_binary(
            bin_path,
            CrcCheckedReader::new(limited, entry.crc32, entry.uncomp_size),
            limit,
            identity,
        ),
        8 => install_binary(
            bin_path,
            CrcCheckedReader::new(
                flate2::read::DeflateDecoder::new(limited),
                entry.crc32,
                entry.uncomp_size,
            ),
            limit,
            identity,
        ),
        other => Err(zip_corrupt(format!(
            "unsupported compression method {other}"
        ))),
    }
}

/// Strip a single leading `./` or `/`.
pub(super) fn strip_lead(s: &str) -> &str {
    if let Some(rest) = s.strip_prefix("./") {
        rest
    } else if let Some(rest) = s.strip_prefix('/') {
        rest
    } else {
        s
    }
}

/// Stream the executable from `binary` into `bin_path` atomically, owner-only,
/// refusing it past `limit` bytes, then write the `.ok` completion marker last
/// with the digest of exactly the bytes written.
pub(super) fn install_binary(
    bin_path: &Path,
    binary: impl Read,
    limit: u64,
    identity: &AssetIdentity,
) -> Result<(), Failure> {
    let dir = bin_path.parent().ok_or_else(|| {
        Failure::new(
            ErrorCode::ExecutionFailed,
            format!("bin path has no parent: {bin_path:?}"),
        )
    })?;
    octocode_io::atomic::create_private_dir_all(dir).map_err(|e| {
        Failure::new(
            ErrorCode::FileAccessFailed,
            format!("creating {dir:?}: {e}"),
        )
    })?;

    let over_limit = std::cell::Cell::new(false);
    let (size, binary_sha256) =
        octocode_io::atomic::write_atomic_with(bin_path, 0o700, false, |file| {
            let copied = octocode_engine::digest::copy_hashed(binary.take(limit + 1), file)?;
            if copied.0 > limit {
                over_limit.set(true);
                return Err(std::io::Error::other(format!(
                    "Archive output exceeds the {limit}-byte limit."
                )));
            }
            Ok(copied)
        })
        .map_err(|e| {
            let code = if over_limit.get() {
                ErrorCode::ContentSecurityLimit
            } else {
                ErrorCode::FileAccessFailed
            };
            Failure::new(code, format!("installing {bin_path:?}: {e}"))
        })?;

    let marker = cache_marker(identity, &binary_sha256, size);
    octocode_io::atomic::write_atomic_mode(
        &marker_path(bin_path),
        marker.to_string().as_bytes(),
        0o600,
        false,
    )
    .map_err(|e| {
        Failure::new(
            ErrorCode::FileAccessFailed,
            format!("writing completion marker: {e}"),
        )
    })?;
    Ok(())
}

/// Remove the spool and atomic-write temporaries an interrupted installer left
/// in `dir`. Only installers holding the directory's lock write there, so none
/// of them is still in use.
pub(super) fn sweep_interrupted_installs(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let leftover = name.starts_with('.')
            && (name.ends_with(&format!(".{SPOOL_SUFFIX}")) || name.ends_with(".tmp"));
        if leftover {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The spooled download, removed however provisioning ends.
pub(super) struct Spool(pub(super) PathBuf);

impl Drop for Spool {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Remove a server from the managed cache only (never external installs). Guards
/// deletion to inside `root`.
pub(crate) fn uninstall_server(root: &Path, name: &str, platform: &str) -> bool {
    let Some(bin_path) = cached_server_bin_path(root, name, platform) else {
        return false;
    };
    // <root>/<server>
    let Some(server_dir) = bin_path.parent().and_then(Path::parent) else {
        return false;
    };
    if !server_dir.exists() {
        return false;
    }
    let (Ok(server_dir), Ok(root)) = (server_dir.canonicalize(), root.canonicalize()) else {
        return false;
    };
    if !server_dir.starts_with(&root) || server_dir == root {
        return false;
    }
    std::fs::remove_dir_all(&server_dir).is_ok()
}
