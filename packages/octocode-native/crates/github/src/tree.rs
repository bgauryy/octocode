use super::{ProviderError, ProviderErrorKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ContentsEntry {
    pub name: String,
    pub path: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub sha: Option<String>,
    /// The entry's git object URL: a submodule, which a listing types `file`
    /// with size 0, points at the other repository's tree.
    #[serde(default)]
    pub git_url: Option<String>,
}

impl ContentsEntry {
    /// A submodule: the listing types it `file`, but its object is a tree of
    /// another repository, or, for a gitlink `.gitmodules` does not name, it
    /// is empty with no object URL at all (every blob has one).
    #[must_use]
    pub fn is_submodule(&self) -> bool {
        self.kind == "submodule"
            || (self.kind == "file"
                && match self.git_url.as_deref() {
                    Some(url) => url.contains("/git/trees/"),
                    None => self.size == Some(0),
                })
    }
}

#[derive(Clone, Debug)]
pub struct ContentsListing {
    pub entries: Vec<ContentsEntry>,
    pub raw_entry_count: usize,
}

/// A contents response: an array listing, or one entry for a file path.
pub(super) fn parse_contents_listing(body: &[u8]) -> Result<ContentsListing, ProviderError> {
    // Decode only listing fields. Building a Value first would also own
    // every URL and, on a file response, its entire base64 payload.
    let response_error = || {
        ProviderError::new(
            ProviderErrorKind::Decode,
            "invalid GitHub repository contents response",
        )
    };
    let decode_error = |error: serde_json::Error| {
        if error.is_data() {
            ProviderError::new(
                ProviderErrorKind::Decode,
                "invalid GitHub repository contents entry",
            )
        } else {
            response_error()
        }
    };
    let entries: Vec<ContentsEntry> = match body.trim_ascii_start().first() {
        Some(b'[') => serde_json::from_slice(body).map_err(decode_error)?,
        Some(b'{') => vec![serde_json::from_slice(body).map_err(decode_error)?],
        _ => return Err(response_error()),
    };
    Ok(ContentsListing {
        raw_entry_count: entries.len(),
        entries,
    })
}

#[cfg(test)]
mod submodule_tests;
