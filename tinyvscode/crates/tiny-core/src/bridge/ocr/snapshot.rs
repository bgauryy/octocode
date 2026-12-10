//! Content-addressed OCR evidence. Continuations never read a changed image or rerun recognition.
use super::{Bridge, MAX_VIEWER_BYTES};
use anyhow::{Context as _, Result, ensure};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use std::{
    fs,
    io::{Read as _, Write as _},
    path::Path,
};
use tiny_agent::window::{CallContext, OcrLines, OcrQuery};

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub(super) fn recognize(bridge: &Bridge, call: &CallContext, query: &OcrQuery) -> Result<OcrLines> {
    ensure!(!call.is_cancelled(), "cancelled");
    let resolved = bridge.resolve(&query.path)?;
    let directory = bridge.home.join("agent-artifacts").join("ocr");
    private_directory(&directory)?;
    if let Some(id) = &query.snapshot {
        return load(&directory, &resolved.full, &query.languages, id);
    }
    let mut bytes = Vec::new();
    fs::File::open(&resolved.full)?
        .take(MAX_VIEWER_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_VIEWER_BYTES,
        "Image exceeds OCR size limit"
    );
    // Decode an immutable copy: the revision and recognition must describe the same bytes.
    let mut image = tempfile::NamedTempFile::new_in(&directory)?;
    image.write_all(&bytes)?;
    let mut found = super::recognize_in_worker(image.path(), call, query)?;
    ensure!(!call.is_cancelled(), "cancelled");
    let record = json!({"path":resolved.full,"revision":digest(&bytes),"languages":query.languages,"result":found});
    let encoded = serde_json::to_vec(&record)?;
    let id = digest(&encoded);
    let target = directory.join(format!("{id}.json"));
    let mut artifact = tempfile::NamedTempFile::new_in(&directory)?;
    artifact.write_all(&encoded)?;
    artifact.as_file().sync_all()?;
    if let Err(error) = artifact.persist_noclobber(&target) {
        ensure!(
            error.error.kind() == std::io::ErrorKind::AlreadyExists,
            "Could not persist OCR snapshot: {}",
            error.error
        );
    }
    found.snapshot = Some(id);
    Ok(found)
}

fn private_directory(path: &Path) -> Result<()> {
    let mut current = std::path::PathBuf::new();
    for component in path.components() {
        current.push(component);
        if let Ok(meta) = fs::symlink_metadata(&current) {
            ensure!(
                !meta.file_type().is_symlink(),
                "OCR artifact directory cannot traverse symlinks"
            );
        } else {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt as _;
                builder.mode(0o700);
            }
            if let Err(error) = builder.create(&current) {
                ensure!(
                    error.kind() == std::io::ErrorKind::AlreadyExists,
                    "Create OCR artifact directory: {error}"
                );
            }
        }
    }
    Ok(())
}

fn load(directory: &Path, image_path: &Path, languages: &[String], id: &str) -> Result<OcrLines> {
    ensure!(
        id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit()),
        "Invalid OCR snapshot"
    );
    let file = directory.join(format!("{id}.json"));
    ensure!(
        !fs::symlink_metadata(&file)
            .context("OCR snapshot expired or unavailable; start a new recognition")?
            .file_type()
            .is_symlink(),
        "Invalid OCR snapshot file"
    );
    let bytes = fs::read(file)?;
    ensure!(digest(&bytes) == *id, "OCR snapshot integrity check failed");
    let record: serde_json::Value = serde_json::from_slice(&bytes)?;
    ensure!(
        record["path"] == json!(image_path) && record["languages"] == json!(languages),
        "OCR snapshot belongs to another image or language request"
    );
    let mut found: OcrLines = serde_json::from_value(record["result"].clone())?;
    found.snapshot = Some(id.to_owned());
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn immutable_snapshot_survives_image_changes_and_rejects_tampering_or_other_scope() {
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-ocr-snapshot-tests");
        fs::create_dir_all(&scratch).unwrap();
        let root = tempfile::tempdir_in(scratch).unwrap();
        let image = root.path().join("image.png");
        fs::write(&image, b"before").unwrap();
        let result = OcrLines {
            snapshot: None,
            engine: "fixture".into(),
            languages: vec![],
            lines: vec![json!({"text":"before"})],
        };
        let bytes = serde_json::to_vec(
            &json!({"path":image,"languages":[],"revision":digest(b"before"),"result":result}),
        )
        .unwrap();
        let id = digest(&bytes);
        let file = root.path().join(format!("{id}.json"));
        fs::write(&file, &bytes).unwrap();
        fs::write(&image, b"after").unwrap();
        assert_eq!(
            load(root.path(), &image, &[], &id).unwrap().lines[0]["text"],
            "before"
        );
        assert!(load(root.path(), &image, &["en".into()], &id).is_err());
        assert!(load(root.path(), &root.path().join("other.png"), &[], &id).is_err());
        fs::write(&file, b"tampered").unwrap();
        assert!(load(root.path(), &image, &[], &id).is_err());
        fs::remove_file(&file).unwrap();
        assert!(
            load(root.path(), &image, &[], &id)
                .unwrap_err()
                .to_string()
                .contains("expired")
        );
    }
}
