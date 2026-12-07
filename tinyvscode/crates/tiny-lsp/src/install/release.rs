//! A pinned release: download with progress, verify its SHA-256, unpack, and move into
//! `<home>/<tag>/` with a [`MARKER`].

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::files::{content_length, make_executable, sha256_of, verify_contained_tree};
use super::job::Job;
use super::step::Step;
use super::{Event, Failure, InstalledCommand, MARKER, PARTIAL, fail};
use crate::catalog::{Archive, Asset, Release};

impl Job {
    pub(super) fn release(&mut self, release: &Release) -> Result<InstalledCommand, Failure> {
        let (asset, name) = self.pinned_asset(release)?;
        let partial = self.home.join(PARTIAL);
        let _ = std::fs::remove_dir_all(&partial);
        std::fs::create_dir_all(&partial)
            .map_err(|err| fail(format!("could not create {}: {err}", partial.display())))?;
        let file = partial.join(&name);
        let done = self.download(release, &asset, &file)?;
        let actual = self.verify(&file, &name, &asset)?;
        let unpacked = partial.join("unpacked");
        let bin_rel = release.expand(&asset.bin);
        self.unpack(&asset, &file, &unpacked, &bin_rel, &name)?;
        let target = self.place(release, &unpacked, &name, &actual, done)?;
        let _ = std::fs::remove_dir_all(&partial);
        Ok(InstalledCommand {
            program: target.join(bin_rel),
            args: self.entry.args(),
            env: Vec::new(),
        })
    }

    /// This platform's asset and its file name; refused unless it is pinned to a SHA-256.
    fn pinned_asset(&self, release: &Release) -> Result<(Asset, String), Failure> {
        let platform = &self.installer.platform;
        let asset = release
            .asset_for(platform)
            .ok_or_else(|| fail(format!("{} has no {platform} download", self.entry.name)))?
            .clone();
        if asset.sha256.is_empty() {
            return Err(fail(format!(
                "{} {} is not pinned to a SHA-256 (run scripts/lsp-lock.mjs); the download is refused",
                self.entry.name, release.tag
            )));
        }
        let name = release.expand(&asset.name);
        if name.contains('/') || name.contains('\\') || name.starts_with('.') {
            return Err(fail(format!("`{name}` is not a file name")));
        }
        Ok((asset, name))
    }

    /// Downloads the asset to `file`, reporting its size against the total (from a first
    /// `curl -sIL`, else the lock's); returns the bytes downloaded.
    fn download(&mut self, release: &Release, asset: &Asset, file: &Path) -> Result<u64, Failure> {
        let url = release.url(&self.installer.download_base, asset);
        let mut head = Step::new("curl", ["-sIL", url.as_str()]);
        head.echo = false;
        let total = match self.step(&head) {
            Ok(headers) => content_length(&headers),
            Err(failure) if failure.cancelled || self.cancelled() => return Err(failure),
            Err(_) => None,
        }
        .or((asset.size > 0).then_some(asset.size));
        self.line(format!("Downloading {url}"));
        let mut download = Step::new(
            "curl",
            [
                OsString::from("-fL"),
                "--silent".into(),
                "--show-error".into(),
                "-o".into(),
                file.to_path_buf().into_os_string(),
                url.clone().into(),
            ],
        );
        download.watch = Some((file.to_path_buf(), total));
        self.step(&download)?;
        let done = std::fs::metadata(file).map_or(0, |meta| meta.len());
        self.emit(Event::Progress { done, total });
        Ok(done)
    }

    /// The download's SHA-256, refused (and the file deleted) unless it is the pinned one.
    fn verify(&mut self, file: &Path, name: &str, asset: &Asset) -> Result<String, Failure> {
        let actual =
            sha256_of(file).map_err(|err| fail(format!("could not read the download: {err}")))?;
        if actual != asset.sha256 {
            let _ = std::fs::remove_file(file);
            return Err(fail(format!(
                "{name} does not match its pinned SHA-256 (expected {}, got {actual}); the download was deleted",
                asset.sha256
            )));
        }
        self.line(format!("Verified SHA-256 {actual}"));
        Ok(actual)
    }

    /// Unpacks `file` into `unpacked` by its archive kind, refuses escaping symlinks, and
    /// makes the asset's program executable.
    fn unpack(
        &mut self,
        asset: &Asset,
        file: &Path,
        unpacked: &Path,
        bin_rel: &str,
        name: &str,
    ) -> Result<(), Failure> {
        std::fs::create_dir_all(unpacked).map_err(|err| fail(err.to_string()))?;
        let bin = unpacked.join(bin_rel);
        let file_arg = || file.to_path_buf().into_os_string();
        let into = || unpacked.to_path_buf().into_os_string();
        match asset.archive {
            Archive::Raw => {
                if let Some(parent) = bin.parent() {
                    std::fs::create_dir_all(parent).map_err(|err| fail(err.to_string()))?;
                }
                std::fs::rename(file, &bin).map_err(|err| fail(err.to_string()))?;
            }
            Archive::Gz => {
                if let Some(parent) = bin.parent() {
                    std::fs::create_dir_all(parent).map_err(|err| fail(err.to_string()))?;
                }
                let mut step = Step::new("gzip", [OsString::from("-dc"), file_arg()]);
                step.stdout_to = Some(bin.clone());
                self.step(&step)?;
            }
            Archive::Zip => {
                let args = [
                    OsString::from("-q"),
                    "-o".into(),
                    file_arg(),
                    "-d".into(),
                    into(),
                ];
                self.step(&Step::new("unzip", args))?;
            }
            Archive::TarGz | Archive::TarXz => {
                let flags = if asset.archive == Archive::TarGz {
                    "-xzf"
                } else {
                    "-xJf"
                };
                let args = [OsString::from(flags), file_arg(), "-C".into(), into()];
                self.step(&Step::new("tar", args))?;
            }
        }
        verify_contained_tree(unpacked)?;
        if !bin.is_file() {
            return Err(fail(format!("{name} holds no {bin_rel}")));
        }
        make_executable(&bin)
            .map_err(|err| fail(format!("could not make {bin_rel} executable: {err}")))
    }

    /// Moves the unpacked asset to `<home>/<tag>/` and writes what was verified into its
    /// [`MARKER`]; returns that folder.
    fn place(
        &self,
        release: &Release,
        unpacked: &Path,
        name: &str,
        sha256: &str,
        size: u64,
    ) -> Result<PathBuf, Failure> {
        let target = self.home.join(&release.tag);
        let _ = std::fs::remove_dir_all(&target);
        std::fs::rename(unpacked, &target)
            .map_err(|err| fail(format!("could not move the install into place: {err}")))?;
        let marker = serde_json::json!({
            "server": self.entry.name,
            "repo": release.repo,
            "tag": release.tag,
            "asset": name,
            "sha256": sha256,
            "size": size,
        });
        std::fs::write(target.join(MARKER), marker.to_string())
            .map_err(|err| fail(err.to_string()))?;
        Ok(target)
    }
}
