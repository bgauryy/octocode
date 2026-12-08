//! A manifest snapshot for an explicitly selected directory of skill bundles.
use super::{
    confined::{self, read},
    frontmatter,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(super) struct Catalog {
    pub skills: BTreeMap<String, Value>,
    files: BTreeMap<String, Resource>,
}
struct Resource {
    path: PathBuf,
    meta: Value,
    frontmatter: Option<Value>,
    digest: String,
    size: usize,
}
fn digest(bytes: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}
fn mime(path: &Path, bytes: &[u8]) -> &'static str {
    match path.extension().and_then(|s| s.to_str()) {
        Some("md") => "text/markdown",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("pdf") => "application/pdf",
        Some("svg") => "image/svg+xml",
        _ if std::str::from_utf8(bytes).is_ok() && !bytes.contains(&0) => "text/plain",
        _ => "application/octet-stream",
    }
}
fn uri(path: &Path) -> Result<String> {
    let mut url = url::Url::parse("skill://local/")?;
    {
        let mut parts = url
            .path_segments_mut()
            .map_err(|()| anyhow::anyhow!("Invalid resource URL"))?;
        parts.clear();
        for part in path.components() {
            let s = part.as_os_str().to_str().context("Invalid filename")?;
            ensure!(
                !s.contains(['\\', ':']) && !s.chars().any(char::is_control),
                "Invalid filename"
            );
            parts.push(s);
        }
    }
    Ok(url.into())
}

impl Catalog {
    pub fn load(root: &Path) -> Result<Self> {
        let mut result = Self {
            skills: BTreeMap::new(),
            files: BTreeMap::new(),
        };
        for (name, kind) in confined::entries(root, Path::new(""))? {
            if kind != confined::Kind::Directory {
                continue;
            }
            let path = Path::new(&name).join("SKILL.md");
            let Ok(bytes) = read(root, &path) else {
                continue;
            };
            let Ok(frontmatter) = frontmatter(&bytes, &name) else {
                continue;
            };
            let files = bundle(root, &name, &frontmatter, &bytes)?;
            for (uri, descriptor) in &files {
                if let Some(frontmatter) = &descriptor.frontmatter {
                    let prefix = uri.strip_suffix("SKILL.md").context("Invalid skill URI")?;
                    let manifest = files
                        .range(prefix.to_owned()..)
                        .take_while(|(uri, _)| uri.starts_with(prefix))
                        .map(|(uri, f)| json!({"uri":uri,"size":f.size,"digest":f.digest}))
                        .collect::<Vec<_>>();
                    result.skills.insert(
                        uri.clone(),
                        json!({"uri":uri,"frontmatter":frontmatter,"resources":manifest}),
                    );
                }
            }
            result.files.extend(files);
        }
        Ok(result)
    }

    pub fn resources(&self) -> impl Iterator<Item = &Value> {
        self.files.values().map(|entry| &entry.meta)
    }

    pub fn content(&self, root: &Path, uri: &str) -> Result<Value> {
        let file = self.files.get(uri).context("Unknown exported resource")?;
        let bytes = read(root, &file.path)?;
        ensure!(
            file.size == bytes.len() && file.digest == digest(&bytes),
            "Resource changed; refresh the skill manifest"
        );
        let mut result = json!({"uri":uri,"mimeType":file.meta["mimeType"]});
        if !bytes.contains(&0)
            && let Ok(text) = std::str::from_utf8(&bytes)
        {
            result["text"] = json!(text);
        } else {
            result["blob"] = json!(STANDARD.encode(bytes));
        }
        Ok(result)
    }
}

fn bundle(
    root: &Path,
    name: &str,
    primary: &Value,
    descriptor: &[u8],
) -> Result<BTreeMap<String, Resource>> {
    let main = Path::new(name).join("SKILL.md");
    let mut dirs = vec![PathBuf::from(name)];
    let mut files = BTreeMap::new();
    while let Some(dir) = dirs.pop() {
        for (leaf, kind) in confined::entries(root, &dir)? {
            let path = dir.join(&leaf);
            match kind {
                confined::Kind::Directory => {
                    dirs.push(path);
                    continue;
                }
                confined::Kind::Other => continue,
                confined::Kind::File => {}
            }
            let bytes = if path == main {
                descriptor.to_vec()
            } else {
                read(root, &path)?
            };
            let uri = uri(&path)?;
            let digest = digest(&bytes);
            let size = bytes.len();
            let mut meta = json!({"uri":uri,"name":leaf,"mimeType":mime(&path,&bytes),"size":size});
            let frontmatter = if path == main {
                Some(primary.clone())
            } else if leaf == "SKILL.md" {
                dir.file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| frontmatter(&bytes, n).ok())
            } else {
                None
            };
            if let Some(fields) = &frontmatter {
                meta["name"] = fields["name"].clone();
                meta["description"] = fields["description"].clone();
            }
            files.insert(
                uri,
                Resource {
                    path,
                    meta,
                    frontmatter,
                    digest,
                    size,
                },
            );
        }
    }
    ensure!(
        files.contains_key(&uri(&main)?),
        "Skill descriptor changed during indexing"
    );
    Ok(files)
}
