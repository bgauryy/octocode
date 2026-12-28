use super::commands::{run_clean, run_install};
use super::download::{download_client, download_error, download_policy};
use super::install::install_binary;
use super::live_check::run_live;
use super::status::{masked_args, run_status};
use super::upstream::{Attestation, GitHub, Upstream};
use super::*;
use flate2::{Compression, write::GzEncoder};
use octocode_lsp::config::LspDiscoveryOptions;
use octocode_lsp::managed::{ArchiveKind, AssetIdentity, AssetLock, ManifestAsset, marker_path};
mod attestation;
mod commands;
mod downloads;
mod install;
mod provision;
mod reports;
mod three_way;

fn parse(args: &[&str]) -> Result<LspServerCommand, clap::Error> {
    #[derive(clap::Parser)]
    struct Cli {
        #[command(subcommand)]
        command: LspServerCommand,
    }
    <Cli as clap::Parser>::try_parse_from(std::iter::once("lsp-server").chain(args.iter().copied()))
        .map(|cli| cli.command)
}

/// The asset identity the manifest and lock name; resolve only trusts
/// markers naming it.
fn locked_identity(name: &str, platform: &str) -> AssetIdentity {
    AssetIdentity::locked(name, platform).expect("locked asset")
}

use std::io::Write;

fn gz(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).expect("gz write");
    encoder.finish().expect("gz finish")
}

fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = u32::try_from(buf.len()).expect("zip offset fits u32");
        let crc = crc32fast::hash(data);
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).expect("deflate write");
        let compressed = encoder.finish().expect("deflate finish");
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).expect("name len fits u16");
        let comp_len = u32::try_from(compressed.len()).expect("comp len fits u32");
        let uncomp_len = u32::try_from(data.len()).expect("uncomp len fits u32");

        // Local file header
        buf.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        buf.extend_from_slice(&20_u16.to_le_bytes()); // version needed
        buf.extend_from_slice(&0_u16.to_le_bytes()); // flags
        buf.extend_from_slice(&8_u16.to_le_bytes()); // deflate
        buf.extend_from_slice(&0_u32.to_le_bytes()); // mod time + date
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&comp_len.to_le_bytes());
        buf.extend_from_slice(&uncomp_len.to_le_bytes());
        buf.extend_from_slice(&name_len.to_le_bytes());
        buf.extend_from_slice(&0_u16.to_le_bytes()); // extra len
        buf.extend_from_slice(name_bytes);
        buf.extend_from_slice(&compressed);

        // Central directory header
        central.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20_u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0_u16.to_le_bytes()); // flags
        central.extend_from_slice(&8_u16.to_le_bytes()); // deflate
        central.extend_from_slice(&0_u32.to_le_bytes()); // mod time + date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&comp_len.to_le_bytes());
        central.extend_from_slice(&uncomp_len.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0_u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0_u16.to_le_bytes()); // disk number
        central.extend_from_slice(&0_u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0_u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = u32::try_from(buf.len()).expect("cd offset fits u32");
    let cd_size = u32::try_from(central.len()).expect("cd size fits u32");
    let count = u16::try_from(entries.len()).expect("entry count fits u16");
    buf.extend_from_slice(&central);

    // End of central directory
    buf.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    buf.extend_from_slice(&0_u16.to_le_bytes()); // disk number
    buf.extend_from_slice(&0_u16.to_le_bytes()); // cd start disk
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(&cd_size.to_le_bytes());
    buf.extend_from_slice(&cd_offset.to_le_bytes());
    buf.extend_from_slice(&0_u16.to_le_bytes()); // comment len
    buf
}

fn asset(archive: ArchiveKind, bin_path: Option<&'static str>) -> ManifestAsset {
    ManifestAsset {
        asset: "tool.bin".to_owned(),
        archive,
        bin_name: "tool".to_owned(),
        bin_path: bin_path.map(str::to_owned),
        lock: None,
    }
}

/// An identity for `download` itself, as a lock generated for it would name.
fn identity_of(download: &[u8]) -> AssetIdentity {
    AssetIdentity {
        repo: "example/tool".to_owned(),
        tag: "v1".to_owned(),
        asset: "tool.bin".to_owned(),
        sha256: octocode_engine::digest::sha256(download),
    }
}

/// Spool `download` the way `fetch` does, then verify and install it with
/// its own digest pinned. Returns the outcome and the cache directory.
fn install_download(
    asset: &ManifestAsset,
    download: &[u8],
    limit: u64,
) -> (Result<Vec<u8>, Failure>, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let spool = dir.path().join("asset.download");
    std::fs::write(&spool, download).expect("spool");
    let bin = dir.path().join("cache").join("tool");
    let result = verify_and_install("tool", asset, &spool, &bin, &identity_of(download), limit)
        .map(|()| std::fs::read(&bin).expect("installed binary"));
    (result, dir)
}

/// Entries in the cache directory, so a failed install proves it left nothing.
fn cache_entries(dir: &tempfile::TempDir) -> Vec<String> {
    std::fs::read_dir(dir.path().join("cache"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Whether a new installer could take the lock at once (the file may stay).
fn lock_is_free(path: &std::path::Path) -> bool {
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()
        .is_some_and(|file| {
            octocode_io::lock::lock_within(file, Duration::ZERO, Duration::from_millis(10)).is_ok()
        })
}

/// Hold the install lock the way a concurrent installer would.
fn hold(path: &std::path::Path) -> octocode_io::lock::LockedFile {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .expect("lock file");
    octocode_io::lock::lock_within(file, Duration::ZERO, Duration::from_millis(10)).expect("held")
}

fn status(file: Option<&str>, json: bool) -> u8 {
    let dir = tempfile::tempdir().expect("tempdir");
    run_status(
        &LspDiscoveryOptions::default(),
        dir.path(),
        "linux-x64",
        file,
        json,
    )
}

/// GitHub as a test needs it: the live digest from `live` (a real
/// [`GitHub`] against a local fixture, or the lock's own digest when
/// `None`), the bytes in `bytes` (`None` = must not download), and a fixed
/// attestation answer.
struct Fake {
    live: Option<GitHub>,
    bytes: Option<Vec<u8>>,
    attestation: Attestation,
}

impl Fake {
    /// Agrees with the lock and serves `bytes`.
    fn serving(bytes: Vec<u8>) -> Self {
        Self {
            live: None,
            bytes: Some(bytes),
            attestation: Attestation::NotChecked("test".into()),
        }
    }
    /// Agrees with the lock and panics on download.
    fn never() -> Self {
        Self {
            bytes: None,
            ..Self::serving(Vec::new())
        }
    }
}

/// Serves an asset whose digest is not the locked one.
fn tampered() -> Fake {
    Fake::serving(gz(b"tampered"))
}

impl Upstream for Fake {
    async fn live_digest(
        &self,
        repo: &str,
        tag: &str,
        asset: &str,
    ) -> Result<Option<String>, String> {
        if let Some(github) = &self.live {
            return github.live_digest(repo, tag, asset).await;
        }
        Ok(octocode_lsp::managed::manifest()
            .values()
            .filter(|server| server.repo == repo && server.release_tag == tag)
            .flat_map(|server| server.platforms.values())
            .find(|entry| entry.asset == asset)
            .and_then(|entry| entry.lock.as_ref())
            .map(|lock| lock.sha256.clone()))
    }
    async fn download(
        &self,
        _url: &str,
        mut file: tokio::fs::File,
        _limit: u64,
    ) -> Result<tokio::fs::File, Failure> {
        let bytes = self.bytes.as_ref().expect("must not fetch");
        tokio::io::AsyncWriteExt::write_all(&mut file, bytes)
            .await
            .map_err(|e| Failure::new(ErrorCode::FileAccessFailed, e.to_string()))?;
        Ok(file)
    }
    async fn attest(&self, _repo: &str, _tag: &str, _sha256: &str) -> Attestation {
        self.attestation.clone()
    }
}

/// A local HTTP server answering every request with `status` and `body`
/// (the GitHub API as a fixture); its base URL.
fn serve(status: u16, body: String) -> String {
    serve_recording(status, body).0
}

/// [`serve`], also handing back the head (request line and headers) of every
/// request it has received.
fn serve_recording(
    status: u16,
    body: String,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let (mut line, mut head) = (String::new(), String::new());
            while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
                head.push_str(&line);
                line.clear();
            }
            seen.lock().expect("requests").push(head);
            let response = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = (&stream).write_all(response.as_bytes());
        }
    });
    (base, requests)
}

/// Entries left in the per-target install directory, the lock aside.
fn install_dir_leftovers(root: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(root.join("rust-analyzer/2026-06-22"))
        .expect("install dir")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != ".lock")
        .collect()
}

#[test]
fn status_masks_secret_named_arguments_in_either_spelling() {
    let args = [
        "--token=abc",
        "--api-key",
        "abc",
        "--log=error",
        "--compile-commands-dir=x",
    ]
    .map(str::to_owned);
    assert_eq!(
        masked_args(&args),
        [
            "--token=***",
            "--api-key",
            "***",
            "--log=error",
            "--compile-commands-dir=x"
        ]
    );
}
