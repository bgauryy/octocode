//! Ranking a project's languages by their share of its files and the manifests that name
//! them. Pure: no file is read.

use std::ffi::OsStr;
use std::path::Path;

use crate::catalog::Catalog;

/// One language's place in a project.
#[derive(Debug, Clone, PartialEq)]
pub struct LanguageShare {
    pub language: String,
    /// Listed files written in it.
    pub files: usize,
    /// `files` over all listed files of a catalog language, 0 to 1.
    pub share: f64,
    /// Build manifests found that name it.
    pub manifests: Vec<String>,
}

impl LanguageShare {
    /// The offer rule, with the caller's threshold: a language with files whose share reaches
    /// `min_share`, or that a manifest names. A manifest lifts a small language, never one with
    /// no files (`pom.xml` names Kotlin too).
    pub fn qualifies(&self, min_share: f64) -> bool {
        self.files > 0 && (self.share >= min_share || !self.manifests.is_empty())
    }
}

fn manifest_matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_prefix('*') {
        Some(suffix) => name.len() > suffix.len() && name.ends_with(suffix),
        None => pattern == name,
    }
}

/// Ranks the project's languages: most files first, then a language a manifest names, then by
/// name. `files` is the listing the app built; `manifests` adds build files it found apart from
/// it (a manifest inside `files` counts as well).
#[expect(
    clippy::cast_precision_loss,
    reason = "file counts stay far below 2^52, where f64 is exact; a share is only a ratio"
)]
pub fn project_languages<'a>(
    catalog: &Catalog,
    files: impl IntoIterator<Item = &'a Path>,
    manifests: impl IntoIterator<Item = &'a Path>,
) -> Vec<LanguageShare> {
    let mut shares: Vec<LanguageShare> = catalog
        .languages
        .iter()
        .map(|language| LanguageShare {
            language: language.name.clone(),
            files: 0,
            share: 0.0,
            manifests: Vec::new(),
        })
        .collect();
    let note_manifest = |shares: &mut Vec<LanguageShare>, path: &Path| {
        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
            return;
        };
        for (index, language) in catalog.languages.iter().enumerate() {
            if language
                .manifests
                .iter()
                .any(|pattern| manifest_matches(pattern, name))
                && !shares[index].manifests.iter().any(|known| known == name)
            {
                shares[index].manifests.push(name.to_owned());
            }
        }
    };
    let mut total = 0usize;
    for path in files {
        note_manifest(&mut shares, path);
        let Some(key) = catalog.key_of(path) else {
            continue;
        };
        if let Some(index) = catalog
            .languages
            .iter()
            .position(|language| language.extensions.contains(&key))
        {
            shares[index].files += 1;
            total += 1;
        }
    }
    for path in manifests {
        note_manifest(&mut shares, path);
    }
    shares.retain(|share| share.files > 0 || !share.manifests.is_empty());
    for share in &mut shares {
        share.share = if total == 0 {
            0.0
        } else {
            share.files as f64 / total as f64
        };
    }
    shares.sort_by(|a, b| {
        b.files
            .cmp(&a.files)
            .then(
                b.manifests
                    .is_empty()
                    .cmp(&a.manifests.is_empty())
                    .reverse(),
            )
            .then(a.language.cmp(&b.language))
    });
    shares
}
