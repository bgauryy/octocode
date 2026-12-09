//! Publisher signing & validation `--plugin` CLI subcommands (`keygen`, `sign`, `check`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use tiny_plugin::sig::{generate_keypair, sign_directory, verify_directory};

#[expect(
    clippy::print_stdout,
    reason = "`--plugin keygen` prints generated key files and public key to standard output"
)]
pub(super) fn cmd_keygen(args: impl Iterator<Item = OsString>) -> Result<()> {
    let (mut force, mut out_dir) = (false, None);
    for arg in args {
        let s = arg
            .into_string()
            .map_err(|_| anyhow!("non-UTF-8 argument to `--plugin keygen`"))?;
        match s.as_str() {
            "--force" => force = true,
            _ if s.starts_with('-') => bail!("unknown flag `{s}` for `--plugin keygen`"),
            _ => out_dir = Some(PathBuf::from(s)),
        }
    }
    let out_dir = out_dir.unwrap_or_else(|| PathBuf::from("."));
    let key_path = out_dir.join("publisher.key");
    let pub_path = out_dir.join("publisher.pub");
    if !force {
        for candidate in [&key_path, &pub_path] {
            if std::fs::symlink_metadata(candidate).is_ok() {
                bail!(
                    "refusing to overwrite existing publisher key `{}`; choose a new directory or \
                     pass `--force` to rotate signing identity",
                    candidate.display()
                );
            }
        }
    }
    std::fs::create_dir_all(&out_dir)
        .with_context(|| format!("could not create {}", out_dir.display()))?;
    let (seed_b64, pub_b64, fp) = generate_keypair()?;
    write_secret_key_file(&key_path, &format!("{seed_b64}\n"))?;
    std::fs::write(&pub_path, format!("{pub_b64}\n"))?;
    println!("Key ID:      author:{fp}");
    println!("Public key:  {pub_b64}");
    println!("Wrote {} and {}", pub_path.display(), key_path.display());
    Ok(())
}

fn write_secret_key_file(path: &Path, contents: &str) -> Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .with_context(|| format!("could not write {}", path.display()))?;
        f.write_all(contents.as_bytes())
            .with_context(|| format!("could not write {}", path.display()))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, contents)
            .with_context(|| format!("could not write {}", path.display()))
    }
}

#[expect(
    clippy::print_stdout,
    reason = "`--plugin sign` prints signature details to standard output"
)]
pub(super) fn cmd_sign(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let dir = args
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("`--plugin sign` needs <plugin_dir> <private_key_file>"))?;
    let key_file = args
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("`--plugin sign` needs <private_key_file>"))?;
    let seed = std::fs::read_to_string(&key_file)
        .with_context(|| format!("could not read {}", key_file.display()))?;
    let sig = sign_directory(&dir, seed.trim(), None)?;
    println!(
        "Signed {} (key_id={}, sha256={})",
        dir.display(),
        sig.key_id,
        sig.package_sha256
    );
    Ok(())
}

#[expect(
    clippy::print_stdout,
    reason = "`--plugin check` prints verification summary to standard output"
)]
pub(super) fn cmd_check(
    trusted_keys: &[String],
    mut args: impl Iterator<Item = OsString>,
) -> Result<()> {
    let dir = args
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("`--plugin check` needs <plugin_dir>"))?;
    let (sha, trust) = verify_directory(&dir, trusted_keys)?;
    let plugin = tiny_plugin::Plugin::from_folder(&dir, Box::new(tiny_plugin::NoHost))?;
    plugin.validate_module_imports()?;
    let m = plugin.manifest();
    println!(
        "OK: {} ({}) v{} [{}] sha256={sha}",
        m.name,
        m.id,
        m.version,
        trust.badge_label()
    );
    Ok(())
}
