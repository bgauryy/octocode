//! Pure hook assets from explicitly installed packages, without the plugin host ABI.
use std::io::Read as _;
use std::path::{Component, Path};

use anyhow::{Context, Result, ensure};

pub fn load(plugins: &Path, id: &str, relative: &str) -> Result<Vec<u8>> {
    ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "Invalid hook plugin ID"
    );
    let path = Path::new(relative);
    ensure!(
        !relative.is_empty()
            && path.components().all(|c| matches!(c, Component::Normal(_)))
            && path.extension().is_some_and(|ext| ext == "wasm"),
        "Hook asset must be a package-relative .wasm path"
    );
    ensure!(
        crate::sig::covers_asset(path),
        "Hook asset is outside the signed package file set"
    );
    let plugins = plugins.canonicalize().context("No installed plugins")?;
    let root = plugins
        .join(id)
        .canonicalize()
        .context("Hook plugin is not installed")?;
    ensure!(
        root.starts_with(&plugins),
        "Hook plugin escapes the installed plugins directory"
    );
    let receipt: toml::Table = toml::from_str(
        &std::fs::read_to_string(root.join(".install.toml"))
            .context("Hook plugin needs an installation receipt")?,
    )?;
    ensure!(
        receipt.get("id").and_then(toml::Value::as_str) == Some(id),
        "Hook plugin receipt ID mismatch"
    );
    let (digest, trust) = crate::sig::verify_directory(&root, &[])?;
    ensure!(
        Some(digest.as_str()) == receipt.get("package_sha256").and_then(toml::Value::as_str),
        "Hook plugin changed since installation; reinstall the package"
    );
    let signer = receipt
        .get("signer_pubkey")
        .and_then(toml::Value::as_str)
        .context("Hook plugin receipt has no signer field")?;
    ensure!(
        trust.signer_pubkey().unwrap_or("") == signer,
        "Hook plugin signature changed since installation"
    );
    let full = root
        .join(path)
        .canonicalize()
        .context("Hook module is missing")?;
    ensure!(full.starts_with(&root), "Hook asset escapes its package");
    let mut bytes = Vec::new();
    std::fs::File::open(full)?
        .take(u64::try_from(crate::MAX_EVAL_WASM_BYTES + 1)?)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= crate::MAX_EVAL_WASM_BYTES,
        "Hook module exceeds the pure evaluator limit"
    );
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_hook_executes_and_tampering_is_rejected() {
        check_package(false);
        check_package(true);
    }

    fn check_package(signed: bool) {
        let scratch =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/wasm-hook-packages");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let source = dir.path().join("source");
        let plugins = dir.path().join("plugins");
        std::fs::create_dir_all(source.join("hooks")).unwrap();
        std::fs::write(source.join("plugin.toml"), "manifest_version = 1\nid = 'policy'\nname = 'Policy'\nversion = '1.0.0'\ndescription = 'Pure hooks'\npermissions = []\n").unwrap();
        let wasm =
            wat::parse_str(include_str!("../../../examples/agent-hooks/deny-write.wat")).unwrap();
        std::fs::write(source.join("hooks/check.wasm"), wasm).unwrap();
        std::fs::create_dir_all(source.join("src")).unwrap();
        std::fs::write(source.join("src/unsigned.wasm"), b"excluded").unwrap();
        if signed {
            crate::sig::sign_directory(
                &source,
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
                Some("test-only"),
            )
            .unwrap();
        }
        let package =
            crate::package::PackageSource::parse(source.to_str().unwrap(), false).unwrap();
        crate::package::stage_install(&plugins, &package, None, &[])
            .unwrap()
            .commit(&plugins)
            .unwrap();
        assert!(load(&plugins, "policy", "src/unsigned.wasm").is_err());
        let bytes = load(&plugins, "policy", "hooks/check.wasm").unwrap();
        let output = crate::eval_pure(&bytes, "{}").unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&output).unwrap()["decision"],
            "deny"
        );
        assert!(load(&plugins, "../policy", "hooks/check.wasm").is_err());
        assert!(load(&plugins, "policy", "../check.wasm").is_err());
        if signed {
            let signature = plugins.join("policy/plugin.sig");
            let original = std::fs::read(&signature).unwrap();
            std::fs::remove_file(&signature).unwrap();
            assert!(load(&plugins, "policy", "hooks/check.wasm").is_err());
            std::fs::write(signature, original).unwrap();
        }
        std::fs::write(plugins.join("policy/hooks/check.wasm"), b"replaced").unwrap();
        assert!(load(&plugins, "policy", "hooks/check.wasm").is_err());
        crate::package::uninstall_plugin(&plugins, None, "policy").unwrap();
        assert!(load(&plugins, "policy", "hooks/check.wasm").is_err());
    }
}
