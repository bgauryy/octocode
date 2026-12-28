//! Main-compatible encrypted credentials. File mutation is serialized and atomic.
use super::{StoredCredentials, normalize_host};
use aes_gcm::{
    AesGcm,
    aead::{Aead, Generate, KeyInit, consts::U16},
    aes::Aes256,
};
use octocode_engine::stamp::SourceStamp;
use octocode_github::{ProviderError, ProviderErrorKind};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::{Path, PathBuf},
    time::Duration,
};

// Main uses a 16-byte IV, not the 12-byte Aes256Gcm alias.
type MainCipher = AesGcm<Aes256, U16>;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Document {
    version: u32,
    credentials: BTreeMap<String, StoredCredentials>,
}
impl Default for Document {
    fn default() -> Self {
        Self {
            version: 1,
            credentials: BTreeMap::new(),
        }
    }
}
/// The two files a read decrypts, as their settled stamps: a write
/// replaces a file (a new inode), and a link or permission change moves its
/// change time, so equal stamps are the files the read checked.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Files {
    document: SourceStamp,
    key: SourceStamp,
}

/// Each home's credential for each host as last read, beside the files it
/// was read from: a request whose files are unchanged decrypts nothing and
/// takes no lock. A login or logout replaces the files, so the next request
/// reads them again. Weighed in [`octocode_engine::memory::MEMORY`].
static LOADED: octocode_io::memo::Memo<(PathBuf, String), (Files, Option<StoredCredentials>)> =
    octocode_io::memo::Memo::new(&octocode_engine::memory::MEMORY).reusable();

fn remember(asked: (PathBuf, String), files: Files, loaded: Option<&StoredCredentials>) {
    let weight = asked.0.as_os_str().len()
        + asked.1.len()
        + loaded.map_or(0, |stored| {
            let token = &stored.token;
            [
                &stored.hostname,
                &stored.username,
                &stored.git_protocol,
                &stored.created_at,
                &stored.updated_at,
                &token.token,
                &token.token_type,
            ]
            .iter()
            .map(|text| text.len())
            .chain(
                [
                    &token.refresh_token,
                    &token.expires_at,
                    &token.refresh_token_expires_at,
                ]
                .iter()
                .map(|text| text.as_ref().map_or(0, String::len)),
            )
            .chain(token.scopes.iter().flatten().map(String::len))
            .sum::<usize>()
        })
        + std::mem::size_of::<(Files, Option<StoredCredentials>)>();
    LOADED.insert(
        asked,
        (files, loaded.cloned()),
        weight,
        Some(octocode_engine::memory::IDLE),
    );
}

#[derive(Clone)]
pub(super) struct HomeStore {
    home: PathBuf,
}
impl HomeStore {
    pub(super) fn new(home: &Path) -> Self {
        Self { home: home.into() }
    }
    pub(super) fn load(&self, host: &str) -> Result<Option<StoredCredentials>, ProviderError> {
        let asked = (self.home.clone(), normalize_host(host));
        if let Some(files) = self.files()
            && let Some(hit) = LOADED.get(&asked).filter(|hit| hit.value.0 == files)
        {
            return Ok(hit.value.1.clone());
        }
        if !exists(&self.home.join("credentials.json"))? {
            return Ok(None);
        }
        let _lock = self.lock()?;
        // Stamped under the lock, before the read: writers replace the
        // files only while holding it.
        let files = self.files();
        let loaded = self.read()?.credentials.remove(&asked.1);
        if let Some(files) = files {
            remember(asked, files, loaded.as_ref());
        }
        Ok(loaded)
    }
    /// The settled stamps of the document and its key, `None` when either
    /// is missing or written within its settle window.
    fn files(&self) -> Option<Files> {
        let now = octocode_engine::stamp::settle_clock();
        let stamp = |name: &str| {
            fs::symlink_metadata(self.home.join(name))
                .ok()
                .and_then(|meta| SourceStamp::settled(&meta, now))
        };
        Some(Files {
            document: stamp("credentials.json")?,
            key: stamp(".key")?,
        })
    }
    pub(super) fn save(&self, credentials: &StoredCredentials) -> Result<(), ProviderError> {
        self.save_checked(credentials, None)
    }
    pub(super) fn replace(
        &self,
        previous: &StoredCredentials,
        credentials: &StoredCredentials,
    ) -> Result<(), ProviderError> {
        self.save_checked(credentials, Some(previous))
    }
    fn save_checked(
        &self,
        credentials: &StoredCredentials,
        previous: Option<&StoredCredentials>,
    ) -> Result<(), ProviderError> {
        let host = normalize_host(&credentials.hostname);
        if host.is_empty() || credentials.token.token.trim().is_empty() {
            return Err(failure("invalid stored credential"));
        }
        self.ensure_home()?;
        let _lock = self.lock()?;
        let mut document = self.read()?;
        if let Some(previous) = previous
            && document.credentials.get(&host) != Some(previous)
        {
            return Err(ProviderError::new(
                ProviderErrorKind::Authentication,
                "credential changed during refresh; retry authentication",
            ));
        }
        let mut credentials = credentials.clone();
        credentials.hostname = host.clone();
        document.credentials.insert(host, credentials);
        self.write(&document)
    }
    pub(super) fn delete(&self, host: &str) -> Result<(), ProviderError> {
        if !exists(&self.home.join("credentials.json"))? {
            return Ok(());
        }
        let _lock = self.lock()?;
        let mut document = self.read()?;
        if document.credentials.remove(&normalize_host(host)).is_none() {
            return Ok(());
        }
        if document.credentials.is_empty() {
            fs::remove_file(self.home.join("credentials.json"))
                .map_err(|_| failure("cannot remove credentials"))?;
            fs::remove_file(self.home.join(".key"))
                .map_err(|_| failure("cannot remove credential key"))?;
            self.sync_home()?;
            Ok(())
        } else {
            self.write(&document)
        }
    }
    fn read(&self) -> Result<Document, ProviderError> {
        let Some(encoded) = read_private(&self.home.join("credentials.json"), MAX_FILE_BYTES)?
        else {
            return Ok(Document::default());
        };
        let key = self
            .read_key()?
            .ok_or_else(|| failure("credential key is missing"))?;
        let cipher =
            MainCipher::new_from_slice(&key).map_err(|_| failure("invalid credential key"))?;
        let text =
            std::str::from_utf8(&encoded).map_err(|_| failure("invalid encrypted credentials"))?;
        let parts: Vec<_> = text.trim().split(':').collect();
        if parts.len() != 3 {
            return Err(failure("invalid encrypted credentials"));
        }
        let iv: [u8; 16] = decode(parts[0])?
            .try_into()
            .map_err(|_| failure("invalid credential IV"))?;
        let tag: [u8; 16] = decode(parts[1])?
            .try_into()
            .map_err(|_| failure("invalid credential tag"))?;
        let mut ciphertext = decode(parts[2])?;
        ciphertext.extend_from_slice(&tag);
        let plaintext = cipher
            .decrypt(&iv.into(), ciphertext.as_ref())
            .map_err(|_| failure("credential authentication failed"))?;
        let document: Document = serde_json::from_slice(&plaintext)
            .map_err(|_| failure("invalid credential document"))?;
        if document.version != 1
            || document.credentials.iter().any(|(host, value)| {
                normalize_host(&value.hostname) != *host || value.token.token.trim().is_empty()
            })
        {
            return Err(failure("unsupported or invalid credential document"));
        }
        Ok(document)
    }
    fn read_key(&self) -> Result<Option<[u8; 32]>, ProviderError> {
        read_private(&self.home.join(".key"), 128)?
            .map(|key| {
                let text =
                    std::str::from_utf8(&key).map_err(|_| failure("invalid credential key"))?;
                decode(text.trim())?
                    .try_into()
                    .map_err(|_| failure("invalid credential key"))
            })
            .transpose()
    }
    fn write(&self, document: &Document) -> Result<(), ProviderError> {
        let key = match self.read_key()? {
            Some(key) => key,
            None => {
                let key: [u8; 32] = random()?;
                self.atomic_write(".key", hex::encode(key).as_bytes())?;
                key
            }
        };
        let cipher =
            MainCipher::new_from_slice(&key).map_err(|_| failure("invalid credential key"))?;
        let iv: [u8; 16] = random()?;
        let plaintext =
            serde_json::to_vec(document).map_err(|_| failure("cannot encode credentials"))?;
        let mut encrypted = cipher
            .encrypt(&iv.into(), plaintext.as_ref())
            .map_err(|_| failure("cannot encrypt credentials"))?;
        let tag = encrypted.split_off(encrypted.len() - 16);
        let encoded = format!(
            "{}:{}:{}",
            hex::encode(iv),
            hex::encode(tag),
            hex::encode(encrypted)
        );
        if encoded.len() as u64 > MAX_FILE_BYTES {
            return Err(failure("credential store is too large"));
        }
        self.atomic_write("credentials.json", encoded.as_bytes())
    }
    fn ensure_home(&self) -> Result<(), ProviderError> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&self.home)
            .map_err(|_| failure("cannot create credential home"))
    }
    fn lock(&self) -> Result<octocode_io::lock::LockedFile, ProviderError> {
        let file = private_open(&self.home.join(".credentials.lock"), true)?;
        octocode_io::lock::lock_within(file, Duration::from_secs(5), octocode_io::lock::LOCK_POLL)
            .map_err(|_| failure("cannot lock credential store"))
    }
    fn atomic_write(&self, name: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        let target = self.home.join(name);
        if exists(&target)? {
            let _ = private_open(&target, false)?;
        }
        octocode_io::atomic::write_atomic(&target, bytes, true)
            .map_err(|_| failure("cannot replace credentials"))
    }
    #[cfg_attr(
        not(unix),
        expect(
            clippy::unused_self,
            reason = "only unix syncs the home directory entry; the call is the same on every platform"
        )
    )]
    fn sync_home(&self) -> Result<(), ProviderError> {
        #[cfg(unix)]
        {
            File::open(&self.home)
                .and_then(|file| file.sync_all())
                .map_err(|_| failure("cannot sync credential home"))?;
        }
        Ok(())
    }
}
fn failure(message: &str) -> ProviderError {
    ProviderError::new(ProviderErrorKind::CredentialStoreUnavailable, message)
}
fn random<const N: usize>() -> Result<[u8; N], ProviderError> {
    <[u8; N]>::try_generate().map_err(|_| failure("credential randomness unavailable"))
}
fn decode(text: &str) -> Result<Vec<u8>, ProviderError> {
    hex::decode(text).map_err(|_| failure("invalid encrypted credentials"))
}
fn exists(path: &Path) -> Result<bool, ProviderError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(failure("cannot inspect credential file")),
    }
}
fn private_open(path: &Path, create: bool) -> Result<File, ProviderError> {
    let file = octocode_runtime_base::private_file::open_no_follow(path, create)
        .map_err(|_| failure("cannot open credential file"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let meta = file
            .metadata()
            .map_err(|_| failure("cannot inspect credential file"))?;
        if meta.nlink() != 1 {
            return Err(failure("credential file has multiple links"));
        }
        if meta.permissions().mode() & 0o077 != 0 {
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|_| failure("cannot protect credential file"))?;
        }
    }
    Ok(file)
}
fn read_private(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, ProviderError> {
    if !exists(path)? {
        return Ok(None);
    }
    octocode_runtime_base::private_file::read_limited(private_open(path, false)?, limit)
        .map(Some)
        .map_err(|_| failure("cannot read credential file"))
}
#[cfg(test)]
mod tests;
