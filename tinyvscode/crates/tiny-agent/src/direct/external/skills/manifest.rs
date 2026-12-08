use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(super) struct Entry<'a> {
    uri: &'a str,
    metadata: &'a Value,
    pub revision: String,
    pub files: BTreeMap<&'a str, (&'a str, u64)>,
}
pub(super) fn require_metadata(v: &Value) -> Result<()> {
    ensure!(
        v["resultType"] == "complete"
            && v["ttlMs"].is_u64()
            && matches!(v["cacheScope"].as_str(), Some("public" | "private")),
        "Invalid remote skill result metadata"
    );
    Ok(())
}
fn uri(v: &Value) -> Result<&str> {
    let value = v.as_str().context("Missing MCP skill URI")?;
    ensure!(
        !value.chars().any(char::is_control) && url::Url::parse(value).is_ok(),
        "Invalid MCP skill URI"
    );
    Ok(value)
}
fn directory(uri: &str) -> Result<&str> {
    let parent = uri
        .strip_suffix("/SKILL.md")
        .context("Invalid skill descriptor URI")?;
    parent
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .context("Invalid skill directory")
}

impl<'a> Entry<'a> {
    pub fn parse(v: &'a Value, server: &str) -> Result<Self> {
        let descriptor = uri(&v["uri"])?;
        let metadata = &v["frontmatter"];
        ensure!(
            metadata["name"] == directory(descriptor)?
                && metadata["description"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty()),
            "Invalid advertised skill frontmatter"
        );
        let resources = v["resources"]
            .as_array()
            .context("Remote skill requires a fixed file manifest")?;
        let mut files = BTreeMap::new();
        let mut total = 0;
        for f in resources {
            let path = uri(&f["uri"])?;
            let digest = f["digest"]
                .as_str()
                .and_then(|d| d.strip_prefix("sha256:"))
                .filter(|d| {
                    d.len() == 64
                        && d.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
                .context("Invalid remote skill SHA-256 digest")?;
            let size = f["size"]
                .as_u64()
                .context("Missing remote skill resource size")?;
            total = u64::checked_add(total, size).context("Skill too large")?;
            ensure!(
                files.insert(path, (digest, size)).is_none(),
                "Duplicate remote skill manifest URI"
            );
        }
        ensure!(
            files.contains_key(descriptor) && files.len() <= 512 && total <= 16 * 1024 * 1024,
            "Invalid or oversized remote skill manifest"
        );
        let identity = json!([server, descriptor, metadata, files]);
        let revision = format!(
            "sha256:{}",
            hex::encode(Sha256::digest(serde_json::to_vec(&identity)?))
        );
        Ok(Self {
            uri: descriptor,
            metadata,
            revision,
            files,
        })
    }

    pub fn verify(
        &self,
        resource: &str,
        expected: &(&str, u64),
        response: &Value,
    ) -> Result<Vec<u8>> {
        let items = response["contents"]
            .as_array()
            .context("Missing MCP resource contents")?;
        let [item] = items.as_slice() else {
            anyhow::bail!("Expected exactly one remote skill resource")
        };
        ensure!(
            item["uri"] == resource,
            "Skill resource returned a different URI"
        );
        let bytes = match (item["text"].as_str(), item["blob"].as_str()) {
            (Some(text), None) => text.as_bytes().to_vec(),
            (None, Some(blob)) => STANDARD
                .decode(blob)
                .context("Invalid skill resource encoding")?,
            _ => anyhow::bail!("Invalid remote skill content"),
        };
        ensure!(
            bytes.len() as u64 == expected.1 && hex::encode(Sha256::digest(&bytes)) == expected.0,
            "Skill file size or digest changed; refresh and approve again"
        );
        if resource == self.uri {
            ensure!(
                crate::skills::frontmatter(&bytes, directory(self.uri)?)? == *self.metadata,
                "Skill descriptor frontmatter differs from its manifest"
            );
        }
        Ok(bytes)
    }
}

pub(super) fn summary(v: &Value, server: &str) -> Result<Value> {
    if v["resources"] == "dynamic" {
        return Ok(
            json!({"server":server,"uri":uri(&v["uri"])?,"frontmatter":v["frontmatter"],"manifest":"dynamic","available":false}),
        );
    }
    let entry = Entry::parse(v, server)?;
    Ok(
        json!({"server":server,"uri":entry.uri,"frontmatter":entry.metadata,"revision":entry.revision,"resources":v["resources"]}),
    )
}

pub(super) fn page(bytes: &[u8], offset: u64) -> Result<Value> {
    let start = usize::try_from(offset)?;
    ensure!(
        start <= bytes.len(),
        "Skill resource offset is beyond its end"
    );
    let mut end = (start + 64 * 1024).min(bytes.len());
    let (encoding, content) = if let Ok(text) = std::str::from_utf8(bytes) {
        ensure!(
            text.is_char_boundary(start),
            "Skill resource offset splits UTF-8"
        );
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        ("utf8", text[start..end].to_owned())
    } else {
        ("base64", STANDARD.encode(&bytes[start..end]))
    };
    let mut result =
        json!({"encoding":encoding,"offset":start,"size":bytes.len(),"untrustedContent":content});
    if end < bytes.len() {
        result["nextOffset"] = json!(end);
    }
    Ok(result)
}
