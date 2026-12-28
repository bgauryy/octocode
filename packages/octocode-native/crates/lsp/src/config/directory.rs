//! A directory-path query's language server: the languages of the
//! directory's files, else of its project markers, decide it.
use super::catalog::{default_server_for_file, typescript_server_fallback};
use super::types::LspDiscoveryOptions;
use super::user_config::user_configured_extensions;
use super::workspace_root::{
    SKIPPED_DIRS, SOURCE_FAMILIES, representative_source_for, workspace_root_languages,
};
use crate::types::LspLanguageServerConfig;
use octocode_engine::text::extension_of;
use std::path::Path;

/// Resolve the language server for a directory (the directory-path query
/// shape) searched from `workspace_root`: the server of the file
/// `directory_probe_path_with_options` names, routed as a file-anchored call
/// on it would be. Consults both built-in languages and custom
/// `lsp-servers.json` entries. Returns `None` when neither the directory nor
/// the root implies a language.
pub fn default_server_for_directory(
    directory: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Option<LspLanguageServerConfig> {
    let probe = directory_probe_path_with_options(directory, workspace_root, options)?;
    default_server_for_file(&probe, workspace_root, options)
}

/// [`typescript_server_fallback`] for a directory-path query.
pub fn typescript_server_fallback_for_directory(
    directory: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Option<LspLanguageServerConfig> {
    let probe = directory_probe_path_with_options(directory, workspace_root, options)?;
    typescript_server_fallback(&probe, workspace_root, options)
}

/// The file a directory routes by (including custom `lsp-servers.json`
/// languages): its representative source, else a synthetic file in the
/// language [`directory_languages_with_options`] puts first.
fn directory_probe_path_with_options(
    directory: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Option<String> {
    directory_representative_with_options(directory, workspace_root, options).or_else(|| {
        let extension = directory_languages_with_options(directory, workspace_root, options)
            .into_iter()
            .next()?;
        Some(
            Path::new(workspace_root)
                .join(format!("workspace{extension}"))
                .to_string_lossy()
                .into_owned(),
        )
    })
}

/// The source file a directory-path query opens so the server loads a
/// project, in the language [`directory_languages`] puts first: one inside
/// the directory, else one in the workspace root (a directory of headers
/// or scripts the root's project compiles from elsewhere).
#[must_use]
pub fn directory_representative(directory: &str, workspace_root: &str) -> Option<String> {
    let extension = directory_languages(directory, workspace_root)
        .into_iter()
        .next()?;
    representative_source_for(directory, extension)
        .or_else(|| representative_source_for(workspace_root, extension))
}

/// [`directory_representative`] consulting custom `lsp-servers.json` entries
/// alongside built-in languages.
#[must_use]
pub fn directory_representative_with_options(
    directory: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Option<String> {
    let extension = directory_languages_with_options(directory, workspace_root, options)
        .into_iter()
        .next()?;
    representative_source_for_any(directory, &extension)
        .or_else(|| representative_source_for_any(workspace_root, &extension))
}

/// Find a representative source file for either a built-in family extension or
/// a custom `lsp-servers.json` extension (e.g. `.php`, `.rb`, `.kt`).
fn representative_source_for_any(root: &str, extension: &str) -> Option<String> {
    if let Some(found) = representative_source_for(root, extension) {
        return Some(found);
    }
    let ext_no_dot = extension.strip_prefix('.').unwrap_or(extension);
    if ext_no_dot.is_empty() {
        return None;
    }
    let root_path = Path::new(root);
    let mut queue = std::collections::VecDeque::new();
    let src = root_path.join("src");
    if src.is_dir() {
        queue.push_back(src);
    }
    queue.push_back(root_path.to_path_buf());
    let mut visited = std::collections::HashSet::new();
    while let Some(dir) = queue.pop_front() {
        if !visited.insert(dir.clone()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries = entries.filter_map(Result::ok).collect::<Vec<_>>();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                if !name.starts_with('.') && !SKIPPED_DIRS.contains(&name.as_str()) {
                    queue.push_back(entry.path());
                }
            } else if file_type.is_file() && extension_of(&name, true, "") == ext_no_dot {
                return Some(entry.path().to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// The languages of a directory as representative-source extensions
/// (`.ts`, `.py`, ...), the one that routes it first, each once:
///
/// 1. the directory's own project markers ([`workspace_root_languages`]):
///    it is a project root;
/// 2. else the languages of its source files, most files first: its own
///    files, or those of the first level below it that holds any (a `src`
///    of packages). A folder of Python scripts under a TypeScript
///    workspace is Python's, and a package directory with no manifest of
///    its own is its files' language;
/// 3. else the markers of `workspace_root`, the project it is searched
///    from (a directory with no source file of its own).
///
/// The languages after the first are other sources the directory holds,
/// which a directory-path query does not search.
#[must_use]
pub fn directory_languages(directory: &str, workspace_root: &str) -> Vec<&'static str> {
    let own = workspace_root_languages(directory);
    if !own.is_empty() {
        return own;
    }
    let files = file_languages(Path::new(directory));
    if !files.is_empty() {
        return files;
    }
    workspace_root_languages(workspace_root)
}

/// [`directory_languages`] including custom `lsp-servers.json` languages and
/// their `rootMarkers`.
#[must_use]
pub fn directory_languages_with_options(
    directory: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Vec<String> {
    let custom = user_configured_extensions(workspace_root, options);
    let mut own = marker_languages_with_custom(directory, &custom);
    if !own.is_empty() {
        return own;
    }
    own = file_languages_with_custom(Path::new(directory), &custom);
    if !own.is_empty() {
        return own;
    }
    marker_languages_with_custom(workspace_root, &custom)
}

fn marker_languages_with_custom(dir: &str, custom: &[(String, Vec<String>)]) -> Vec<String> {
    let dir_path = Path::new(dir);
    let mut languages: Vec<String> = Vec::new();
    for (extension, markers) in custom {
        if markers
            .iter()
            .any(|marker| crate::workspace::dir_holds_entry(dir_path, marker))
            && !languages.contains(extension)
        {
            languages.push(extension.clone());
        }
    }
    for built_in in workspace_root_languages(dir) {
        if !languages.iter().any(|existing| existing == built_in) {
            languages.push(built_in.to_owned());
        }
    }
    languages
}

fn file_languages_with_custom(directory: &Path, custom: &[(String, Vec<String>)]) -> Vec<String> {
    let custom_exts: Vec<(String, String)> = custom
        .iter()
        .filter_map(|(ext, _)| {
            let bare = ext.strip_prefix('.')?;
            // Skip extensions already covered by built-in SOURCE_FAMILIES
            // (they share their family slot).
            if SOURCE_FAMILIES
                .iter()
                .any(|(_, members)| members.contains(&bare))
            {
                return None;
            }
            Some((ext.clone(), bare.to_owned()))
        })
        .collect();
    if custom_exts.is_empty() {
        return file_languages(directory)
            .into_iter()
            .map(str::to_owned)
            .collect();
    }
    let built_in_len = SOURCE_FAMILIES.len();
    let total_len = built_in_len + custom_exts.len();
    let mut level = vec![directory.to_path_buf()];
    while !level.is_empty() {
        let mut counts = vec![0usize; total_len];
        let mut below = Vec::new();
        for dir in level {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.filter_map(Result::ok) {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_dir() {
                    if !name.starts_with('.') && !SKIPPED_DIRS.contains(&name.as_str()) {
                        below.push(entry.path());
                    }
                } else if file_type.is_file() {
                    if let Some(family) = family_of_file(&name) {
                        counts[family] += 1;
                    } else {
                        let ext = extension_of(&name, true, "");
                        if let Some(pos) = custom_exts
                            .iter()
                            .position(|(_, bare)| bare.as_str() == ext.as_str())
                        {
                            counts[built_in_len + pos] += 1;
                        }
                    }
                }
            }
        }
        if counts.iter().any(|count| *count > 0) {
            let mut ranked = (0..total_len)
                .filter(|slot| counts[*slot] > 0)
                .collect::<Vec<_>>();
            ranked.sort_by_key(|slot| std::cmp::Reverse(counts[*slot]));
            return ranked
                .into_iter()
                .map(|slot| {
                    if slot < built_in_len {
                        SOURCE_FAMILIES[slot].0.to_owned()
                    } else {
                        custom_exts[slot - built_in_len].0.clone()
                    }
                })
                .collect();
        }
        level = below;
    }
    Vec::new()
}

/// The languages of the source files at the first level of `directory`'s
/// tree that holds any, most files first (ties in [`SOURCE_FAMILIES`]
/// order). The walk skips the directories `first_source_under` skips and
/// ends at that level, so its cost is the tree above the first sources.
fn file_languages(directory: &Path) -> Vec<&'static str> {
    let mut level = vec![directory.to_path_buf()];
    while !level.is_empty() {
        let mut counts = vec![0usize; SOURCE_FAMILIES.len()];
        let mut below = Vec::new();
        for dir in level {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.filter_map(Result::ok) {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_dir() {
                    if !name.starts_with('.') && !SKIPPED_DIRS.contains(&name.as_str()) {
                        below.push(entry.path());
                    }
                } else if file_type.is_file()
                    && let Some(family) = family_of_file(&name)
                {
                    counts[family] += 1;
                }
            }
        }
        if counts.iter().any(|count| *count > 0) {
            let mut ranked = (0..SOURCE_FAMILIES.len())
                .filter(|family| counts[*family] > 0)
                .collect::<Vec<_>>();
            ranked.sort_by_key(|family| std::cmp::Reverse(counts[*family]));
            return ranked
                .into_iter()
                .map(|family| SOURCE_FAMILIES[family].0)
                .collect();
        }
        level = below;
    }
    Vec::new()
}

/// The index in [`SOURCE_FAMILIES`] of the family a file name belongs to.
fn family_of_file(name: &str) -> Option<usize> {
    let extension = extension_of(name, true, "");
    SOURCE_FAMILIES
        .iter()
        .position(|(_, extensions)| extensions.contains(&extension.as_str()))
}
