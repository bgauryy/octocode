//! Deterministic `PACKAGE_SIG_V1` tree hashing and `Ed25519` signature verification (`plugin.sig`).

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ed25519;

const TREE_DOMAIN: &[u8] = b"tinyeditor-plugin-sig-v1\0";
const SIG_DOMAIN: &[u8] = b"tinyeditor-plugin-ed25519-v1\0";
const MAX_SIG_BYTES: u64 = 16 * 1024;

/// Official `bgauryy/tiny-editor` registry root public keys `(key_id, base64_pubkey_32)`.
pub const TINYEDITOR_OFFICIAL_PUBKEYS: &[(&str, &str)] = &[(
    "tinyeditor-official-2026",
    "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=",
)];

const SKIP_TOP_DIRS: &[&str] = &["target", "src", ".git", "node_modules"];
const SKIP_TOP_FILES: &[&str] = &[
    ".install.toml",
    "plugin.sig",
    "Cargo.toml",
    "Cargo.lock",
    ".DS_Store",
];

/// Cryptographic trust classification of an installed or staged plugin package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tier", rename_all = "snake_case")]
pub enum TrustTier {
    /// Signed by an official `bgauryy/tiny-editor` registry root key.
    VerifiedOfficial { key_id: String, public_key: String },
    /// Signed by a third-party publisher `Ed25519` key (`TOFU` pinned in `PLUGIN_GRANTS` or `trusted_keys`).
    VerifiedAuthor {
        key_id: String,
        public_key: String,
        fingerprint: String,
    },
    /// Unsigned package (allowed only in `--dev` mode or explicit local confirmation).
    UnsignedLocalDev,
}

impl TrustTier {
    pub fn badge_label(&self) -> String {
        match self {
            Self::VerifiedOfficial { .. } => "✓ Official".to_owned(),
            Self::VerifiedAuthor { fingerprint, .. } => format!("✓ Signed ({fingerprint})"),
            Self::UnsignedLocalDev => "⚠ Unsigned".to_owned(),
        }
    }

    pub fn signer_pubkey(&self) -> Option<&str> {
        match self {
            Self::VerifiedOfficial { public_key, .. } | Self::VerifiedAuthor { public_key, .. } => {
                Some(public_key.as_str())
            }
            Self::UnsignedLocalDev => None,
        }
    }
}

/// Parsed `plugin.sig` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginSig {
    pub sig_version: u32,
    pub key_id: String,
    pub public_key: String,
    pub package_sha256: String,
    pub signature: String,
}

/// Whether a relative asset is included in the package signature's file set.
pub(crate) fn covers_asset(path: &Path) -> bool {
    let mut parts = path.components();
    let Some(std::path::Component::Normal(first)) = parts.next() else {
        return false;
    };
    let Some(first) = first.to_str() else {
        return false;
    };
    !SKIP_TOP_DIRS.contains(&first)
        && !SKIP_TOP_FILES.contains(&first)
        && parts
            .all(|part| matches!(part, std::path::Component::Normal(name) if name != ".DS_Store"))
}

/// Computes the deterministic `PACKAGE_SIG_V1` `SHA-256` tree digest over shipped files in `dir`.
/// Rejects symlinks anywhere inside the package tree.
pub fn compute_package_digest(dir: &Path) -> Result<([u8; 32], String)> {
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    collect_files(dir, "", &mut files)?;
    files.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));

    let mut hasher = Sha256::new();
    hasher.update(TREE_DOMAIN);
    let mut buf = vec![0u8; 64 * 1024];
    for (rel, full) in &files {
        let file_digest = hash_file_streaming(full, &mut buf)
            .with_context(|| format!("could not read {}", full.display()))?;
        let path_bytes = rel.as_bytes();
        let len = u32::try_from(path_bytes.len())
            .map_err(|_| anyhow!("relative path too long: {rel}"))?;
        hasher.update(len.to_be_bytes());
        hasher.update(path_bytes);
        hasher.update(file_digest);
    }
    let raw: [u8; 32] = hasher.finalize().into();
    Ok((raw, hex_encode(&raw)))
}

fn hash_file_streaming(path: &Path, buf: &mut [u8]) -> std::io::Result<[u8; 32]> {
    use std::io::Read as _;

    let mut file = std::fs::File::open(path)?;
    let mut file_hasher = Sha256::new();
    loop {
        let n = file.read(buf)?;
        if n == 0 {
            break;
        }
        file_hasher.update(&buf[..n]);
    }
    Ok(file_hasher.finalize().into())
}

fn collect_files(
    abs_dir: &Path,
    rel_prefix: &str,
    out: &mut Vec<(String, std::path::PathBuf)>,
) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(abs_dir)
        .with_context(|| format!("could not read directory {}", abs_dir.display()))?
        .collect::<std::io::Result<Vec<_>>>()
        .with_context(|| format!("could not list {}", abs_dir.display()))?;
    entries.sort_by_key(std::fs::DirEntry::file_name);

    for entry in entries {
        let name_os = entry.file_name();
        let Some(name) = name_os.to_str() else {
            bail!("non-UTF-8 file name in {}", abs_dir.display());
        };
        if name == ".DS_Store" {
            continue;
        }
        if rel_prefix.is_empty()
            && (SKIP_TOP_DIRS.contains(&name) || SKIP_TOP_FILES.contains(&name))
        {
            continue;
        }
        let rel = if rel_prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{rel_prefix}/{name}")
        };
        let full = entry.path();
        let meta = std::fs::symlink_metadata(&full)
            .with_context(|| format!("could not stat {}", full.display()))?;
        if meta.file_type().is_symlink() {
            bail!("plugin package contains forbidden symlink `{rel}`");
        }
        if meta.is_dir() {
            collect_files(&full, &rel, out)?;
        } else if meta.is_file() {
            out.push((rel, full));
        }
    }
    Ok(())
}

fn signing_payload(digest: &[u8; 32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(SIG_DOMAIN.len() + 32);
    out.extend_from_slice(SIG_DOMAIN);
    out.extend_from_slice(digest);
    out
}

pub fn pubkey_fingerprint(pub_raw: &[u8; 32]) -> String {
    let digest: [u8; 32] = Sha256::digest(pub_raw).into();
    hex_encode(&digest[..8])
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

/// Verifies `<dir>/plugin.sig` if present and returns `(package_sha256_hex, TrustTier)`.
pub fn verify_directory(
    dir: &Path,
    extra_official_pubkeys: &[String],
) -> Result<(String, TrustTier)> {
    let (digest, hex) = compute_package_digest(dir)?;
    let sig_path = dir.join("plugin.sig");
    if !sig_path.exists() {
        return Ok((hex, TrustTier::UnsignedLocalDev));
    }
    let meta = std::fs::symlink_metadata(&sig_path)
        .with_context(|| format!("could not stat {}", sig_path.display()))?;
    if meta.file_type().is_symlink() || meta.len() > MAX_SIG_BYTES {
        bail!("invalid `plugin.sig` file metadata");
    }
    let text = std::fs::read_to_string(&sig_path)
        .with_context(|| format!("could not read {}", sig_path.display()))?;
    let sig: PluginSig = crate::manifest::types::decode_toml_str(&text)
        .map_err(|err| anyhow!("invalid `plugin.sig`: {err}"))?;
    if sig.sig_version != 1 {
        bail!(
            "unsupported `plugin.sig` sig_version {} (expected 1)",
            sig.sig_version
        );
    }
    if sig.package_sha256 != hex {
        bail!(
            "`plugin.sig` digest mismatch: signed `{}`, computed `{hex}` (package files were modified)",
            sig.package_sha256
        );
    }
    let pub_raw: [u8; 32] = B64
        .decode(sig.public_key.trim())
        .context("`plugin.sig` `public_key` is not valid base64")?
        .try_into()
        .map_err(|_| anyhow!("`plugin.sig` `public_key` must decode to 32 bytes"))?;
    let sig_raw: [u8; 64] = B64
        .decode(sig.signature.trim())
        .context("`plugin.sig` `signature` is not valid base64")?
        .try_into()
        .map_err(|_| anyhow!("`plugin.sig` `signature` must decode to 64 bytes"))?;

    if !ed25519::verify(&pub_raw, &signing_payload(&digest), &sig_raw) {
        bail!(
            "Ed25519 signature verification failed for `{}`",
            dir.display()
        );
    }

    let pub_b64 = B64.encode(pub_raw);
    let is_official = TINYEDITOR_OFFICIAL_PUBKEYS
        .iter()
        .any(|(_, pk)| *pk == pub_b64)
        || extra_official_pubkeys.iter().any(|pk| pk.trim() == pub_b64);

    let tier = if is_official {
        TrustTier::VerifiedOfficial {
            key_id: sig.key_id,
            public_key: pub_b64,
        }
    } else {
        TrustTier::VerifiedAuthor {
            key_id: sig.key_id,
            fingerprint: pubkey_fingerprint(&pub_raw),
            public_key: pub_b64,
        }
    };
    Ok((hex, tier))
}

/// Signs `dir` with `seed_base64` (32-byte `Ed25519` seed) and writes `<dir>/plugin.sig`.
pub fn sign_directory(dir: &Path, seed_base64: &str, key_id: Option<&str>) -> Result<PluginSig> {
    let seed: [u8; 32] = B64
        .decode(seed_base64.trim())
        .context("private key must be base64-encoded 32-byte Ed25519 seed")?
        .try_into()
        .map_err(|_| anyhow!("private key seed must be exactly 32 bytes"))?;
    let pub_raw = ed25519::public_key_from_seed(&seed);
    let fp = pubkey_fingerprint(&pub_raw);
    let resolved_id = key_id.map_or_else(|| format!("author:{fp}"), str::to_owned);

    let (digest, hex) = compute_package_digest(dir)?;
    let sig_raw = ed25519::sign(&seed, &signing_payload(&digest));
    let plugin_sig = PluginSig {
        sig_version: 1,
        key_id: resolved_id,
        public_key: B64.encode(pub_raw),
        package_sha256: hex,
        signature: B64.encode(sig_raw),
    };
    let toml_text = format!(
        "sig_version = 1\nkey_id = {:?}\npublic_key = {:?}\npackage_sha256 = {:?}\nsignature = {:?}\n",
        plugin_sig.key_id, plugin_sig.public_key, plugin_sig.package_sha256, plugin_sig.signature
    );
    std::fs::write(dir.join("plugin.sig"), toml_text)
        .with_context(|| format!("could not write {}/plugin.sig", dir.display()))?;
    Ok(plugin_sig)
}

/// Generates a random 32-byte `Ed25519` `(seed_base64, pubkey_base64, fingerprint)` via `CSPRNG`.
pub fn generate_keypair() -> Result<(String, String, String)> {
    let seed = os_random_32()?;
    let pub_raw = ed25519::public_key_from_seed(&seed);
    Ok((
        B64.encode(seed),
        B64.encode(pub_raw),
        pubkey_fingerprint(&pub_raw),
    ))
}

/// Computes lowercase hex `SHA-256` digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

#[cfg(unix)]
fn os_random_32() -> Result<[u8; 32]> {
    use std::io::Read as _;
    let mut f = std::fs::File::open("/dev/urandom").context("could not open /dev/urandom")?;
    let mut buf = [0u8; 32];
    f.read_exact(&mut buf)
        .context("could not read 32 random bytes")?;
    Ok(buf)
}

#[cfg(not(unix))]
fn os_random_32() -> Result<[u8; 32]> {
    let mut out = [0u8; 32];
    getrandom::fill(&mut out).map_err(|err| anyhow!("OS CSPRNG failed: {err}"))?;
    Ok(out)
}
