//! Read one byte range from an approved bundle-relative resource.
use super::{Digest, Sha256, confined};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub(super) fn read(
    anchor: &Path,
    skill: &Path,
    id: &str,
    path: &str,
    args: &Value,
) -> Result<Value> {
    ensure!(
        !path.contains(['\\', ':', '\0'])
            && path
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != ".."),
        "Use a canonical bundle-relative resource path"
    );
    let offset = args["offset"].as_u64().unwrap_or(0);
    let limit = args["limit"].as_u64().unwrap_or(32768);
    ensure!((1..=65536).contains(&limit), "Invalid resource page size");
    let mut file = confined::resource(anchor, &skill.join(path))?;
    let total = file.metadata()?.len();
    ensure!(offset <= total, "Resource offset exceeds file length");
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    let next = offset + u64::try_from(bytes.len())?;
    let (encoding, data) = match std::str::from_utf8(&bytes) {
        Ok(text) if !text.contains('\0') => ("utf-8", text.to_owned()),
        _ => ("base64", STANDARD.encode(&bytes)),
    };
    Ok(
        json!({"id":id,"path":path,"encoding":encoding,"page_sha256":hex::encode(Sha256::digest(&bytes)),"data":data,"offset":offset,"total_bytes":total,"next_offset":(next<total).then_some(next)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resource_pages_preserve_bytes_and_stay_under_the_selected_bundle() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let anchor = dir.path();
        let skill = Path::new("skills/qa");
        let references = anchor.join(skill).join("references");
        std::fs::create_dir_all(&references).unwrap();
        std::fs::write(references.join("guide"), b"read this").unwrap();
        std::fs::write(references.join("image"), [0, 255, 1]).unwrap();
        let page = |path: &str, args: Value| read(anchor, skill, "personal/qa", path, &args);
        assert_eq!(
            page("references/guide", json!({"limit":4})).unwrap()["data"],
            "read"
        );
        let binary = page("references/image", json!({"limit":2})).unwrap();
        assert_eq!(binary["encoding"], "base64");
        assert_eq!(binary["data"], "AP8=");
        assert_eq!(binary["next_offset"], 2);
        assert_eq!(
            page("references/image", json!({"offset":2})).unwrap()["next_offset"],
            Value::Null
        );
        for invalid in [
            "../outside",
            "/etc/hosts",
            "references/../guide",
            "C:/file",
            "ref\\other",
            "references//guide",
        ] {
            assert!(page(invalid, json!({})).is_err());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(references.join("guide"), references.join("alias")).unwrap();
            assert!(page("references/alias", json!({})).is_err());
        }
    }
}
