//! Whose release a tag is that names no package (`v1.2.3`, `rel/1.2.3`) in a
//! repository that may hold several. The package's own manifest at the tag's
//! commit says: it names this package at this version, or another release.
//! A manifest that could not be read, or whose version the build fills in,
//! says neither.
use super::ReleaseTags;
use crate::artifact::versions;
use octocode_contract_types::ArtifactType;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

/// What a tag's commit says of whose release it is. The text completes
/// `tag <tag> names this version, but …`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Evidence {
    /// The package's manifest there names it at this version.
    Release,
    /// The manifests there name another release.
    Another(String),
    /// No manifest settled it: why.
    Unread(String),
}

/// The package a tag may release, and where its manifest may be.
pub(super) struct Package<'a> {
    pub(super) ecosystem: ArtifactType,
    /// Its name as its manifest states it (a Maven artifactId).
    pub(super) name: &'a str,
    pub(super) version: &'a str,
    /// Where the registry's metadata places it, the likeliest first.
    pub(super) directories: Vec<String>,
    /// The names it goes by inside the repository ([`super::tag_stems`]).
    pub(super) stems: Vec<String>,
}

/// The name and version a manifest states as text; `None` for one it does
/// not (a version the build computes, a property, a placeholder).
#[derive(Debug, Default, Eq, PartialEq)]
struct Declared {
    name: Option<String>,
    version: Option<String>,
}

/// The manifests `ecosystem` builds a package from, whole file names before
/// extensions, the one that states most first.
fn manifest_names(ecosystem: ArtifactType) -> &'static [&'static str] {
    match ecosystem {
        ArtifactType::Npm => &["package.json"],
        ArtifactType::Pypi => &["pyproject.toml", "setup.cfg", "setup.py"],
        ArtifactType::Crates => &["Cargo.toml"],
        ArtifactType::Go => &["go.mod"],
        ArtifactType::Maven => &["pom.xml"],
        ArtifactType::Packagist => &["composer.json"],
        ArtifactType::Rubygems => &[".gemspec"],
        ArtifactType::Nuget => &[".nuspec", ".csproj", ".fsproj"],
    }
}

/// A manifest's place in [`manifest_names`]; `None` for any other file.
fn kind(ecosystem: ArtifactType, path: &str) -> Option<usize> {
    let file = leaf(path);
    manifest_names(ecosystem)
        .iter()
        .position(|name| file == *name || name.strip_prefix('.').is_some() && file.ends_with(name))
}

fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(directory, _)| directory)
}

/// A name as names are compared: in any case, its separators one.
fn key(name: &str) -> String {
    name.to_lowercase().replace(['_', '.'], "-")
}

impl Package<'_> {
    /// The manifests of `listed` that may be this package's, the likeliest
    /// first: where its metadata places it; else the ones named for it or
    /// in a directory named for it, the shallowest first, then the
    /// repository root's.
    fn places<'p>(&self, listed: &[&'p str]) -> Vec<&'p str> {
        let in_order = |mut paths: Vec<&'p str>| {
            paths.sort_by_key(|path| {
                (
                    path.matches('/').count(),
                    directory(path),
                    kind(self.ecosystem, path),
                )
            });
            paths
        };
        for placed in &self.directories {
            let held = listed
                .iter()
                .copied()
                .filter(|path| directory(path) == placed)
                .collect::<Vec<_>>();
            if !held.is_empty() {
                return in_order(held);
            }
        }
        let own = key(leaf(self.name));
        let stems = self
            .stems
            .iter()
            .map(|stem| key(leaf(stem)))
            .collect::<Vec<_>>();
        let named = |path: &str| {
            let stated = leaf(path).rsplit_once('.').map_or("", |(stem, _)| stem);
            key(stated) == own || stems.contains(&key(leaf(directory(path))))
        };
        let (named, rest): (Vec<_>, Vec<_>) = listed.iter().copied().partition(|path| named(path));
        let root = rest
            .into_iter()
            .filter(|path| directory(path).is_empty())
            .collect();
        in_order(named).into_iter().chain(in_order(root)).collect()
    }

    fn is_named(&self, name: &str) -> bool {
        match self.ecosystem {
            ArtifactType::Npm | ArtifactType::Maven | ArtifactType::Go => name == self.name,
            _ => key(name) == key(self.name),
        }
    }

    fn is_at(&self, version: &str) -> bool {
        let version = match self.ecosystem {
            ArtifactType::Maven => crate::artifact::maven::release_version(version),
            _ => version,
        };
        version == self.version
            || (versions::order_of(self.ecosystem).cmp)(version, self.version)
                == Some(std::cmp::Ordering::Equal)
    }
}

/// What the manifests at `commit` say of `package`: one tree read, then the
/// manifests that may be its own, each until one names it.
pub(super) async fn evidence(
    tags: &dyn ReleaseTags,
    owner: &str,
    repo: &str,
    commit: &str,
    package: &Package<'_>,
) -> Evidence {
    let kinds = manifest_names(package.ecosystem).join(" or ");
    let tree = match tags.tree_files(owner, repo, commit).await {
        Ok(tree) => tree,
        Err(cause) => {
            return Evidence::Unread(format!(
                "the repository's files there could not be read ({})",
                cause.describe()
            ));
        }
    };
    let listed = tree
        .paths
        .iter()
        .map(String::as_str)
        .filter(|path| kind(package.ecosystem, path).is_some())
        .collect::<Vec<_>>();
    let mut directories = listed
        .iter()
        .map(|path| directory(path))
        .collect::<Vec<_>>();
    directories.sort_unstable();
    directories.dedup();
    let only = directories.len() == 1 && !tree.truncated;
    let (mut others, mut silent, mut unsettled) = (Vec::new(), Vec::new(), None);
    for path in package.places(&listed) {
        let text = match tags.file_text(owner, repo, commit, path).await {
            Ok(Some(text)) => text,
            Ok(None) => {
                unsettled.get_or_insert_with(|| format!("{path} there gives no text"));
                continue;
            }
            Err(cause) => {
                return Evidence::Unread(format!(
                    "{path} there could not be read ({})",
                    cause.describe()
                ));
            }
        };
        let declared = declared(package.ecosystem, path, &text);
        match (declared.name.as_deref(), declared.version.as_deref()) {
            (Some(name), _) if !package.is_named(name) => others.push(path),
            (Some(_), Some(version)) if package.is_at(version) => return Evidence::Release,
            // A placeholder the release replaces (`0.0.0-development`).
            (Some(_), Some(version)) if !version.starts_with("0.0.0") => {
                return Evidence::Another(format!("{path} there states another version of it"));
            }
            // It is all the repository releases, at whatever version its
            // tags name.
            (Some(_), _) if only => return Evidence::Release,
            (Some(_), _) => {
                unsettled = Some(format!("{path} there names it and states no version"));
            }
            (None, _) => silent.push(path),
        }
    }
    // A manifest that states no name says nothing beside one of its
    // directory that does.
    let named = |path: &&str| {
        others
            .iter()
            .any(|other| directory(other) == directory(path))
    };
    let nameless = silent.into_iter().find(|path| !named(path));
    if let Some(why) = unsettled.or(nameless.map(|path| format!("{path} there states no name"))) {
        return Evidence::Unread(why);
    }
    if tree.truncated {
        return Evidence::Unread(format!(
            "GitHub cut the list of files there before a {kinds} of it showed"
        ));
    }
    if others.is_empty() {
        return Evidence::Unread(format!("no {kinds} of it is there"));
    }
    Evidence::Another(format!("{} there names another package", others.join(", ")))
}

/// What the manifest at `path` states in `text`.
fn declared(ecosystem: ArtifactType, path: &str, text: &str) -> Declared {
    let stem = || {
        leaf(path)
            .rsplit_once('.')
            .map(|(stem, _)| stem.to_owned())
            .filter(|stem| !stem.is_empty())
    };
    match ecosystem {
        ArtifactType::Npm | ArtifactType::Packagist => in_json(text),
        ArtifactType::Crates => in_table(text, "package", quoted),
        ArtifactType::Pypi => match leaf(path) {
            "pyproject.toml" => {
                let project = in_table(text, "project", quoted);
                if project.name.is_some() {
                    project
                } else {
                    in_table(text, "tool.poetry", quoted)
                }
            }
            "setup.cfg" => in_table(text, "metadata", bare),
            _ => text
                .split_once("setup(")
                .map_or_else(Declared::default, |(_, call)| Declared {
                    name: literal(&SETUP_NAME, call),
                    version: literal(&SETUP_VERSION, call),
                }),
        },
        ArtifactType::Maven => {
            let (name, version) = crate::artifact::maven::coordinate(text);
            Declared { name, version }
        }
        ArtifactType::Rubygems => Declared {
            name: literal(&GEM_NAME, text).or_else(stem),
            version: literal(&GEM_VERSION, text),
        },
        ArtifactType::Nuget => Declared {
            name: literal(&NUGET_ID, text).or_else(stem),
            version: literal(&NUGET_VERSION, text),
        },
        // A go.mod states no version.
        ArtifactType::Go => Declared::default(),
    }
}

fn in_json(text: &str) -> Declared {
    let Ok(manifest) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else {
        return Declared::default();
    };
    let stated = |field: &str| manifest[field].as_str().map(str::to_owned);
    Declared {
        name: stated("name"),
        version: stated("version"),
    }
}

/// `name` and `version` of one `[section]` of a TOML or INI text, each
/// where `read` finds text in its value.
fn in_table(text: &str, section: &str, read: fn(&str) -> Option<String>) -> Declared {
    let mut inside = false;
    let mut found = Declared::default();
    for line in text.lines().map(str::trim) {
        if let Some(header) = line.strip_prefix('[') {
            inside = header
                .split_once(']')
                .is_some_and(|(name, _)| name.trim() == section);
            continue;
        }
        let Some((field, value)) = line.split_once('=').filter(|_| inside) else {
            continue;
        };
        match field.trim() {
            "name" if found.name.is_none() => found.name = read(value.trim()),
            "version" if found.version.is_none() => found.version = read(value.trim()),
            _ => {}
        }
    }
    found
}

/// A TOML string's text; `None` for any other value (`{ workspace = true }`).
fn quoted(value: &str) -> Option<String> {
    let quote = value
        .chars()
        .next()
        .filter(|first| matches!(first, '"' | '\''))?;
    let (text, _) = value.strip_prefix(quote)?.split_once(quote)?;
    (!text.is_empty()).then(|| text.to_owned())
}

/// An INI value; `None` for one that names where to read it (`attr: …`).
fn bare(value: &str) -> Option<String> {
    (!value.is_empty() && !value.contains([':', '%'])).then(|| value.to_owned())
}

/// The first value `field` matches, where it is literal text.
fn literal(field: &Regex, text: &str) -> Option<String> {
    let value = field.captures(text)?.get(1)?.as_str().trim();
    (!value.is_empty() && !value.contains(['$', '#'])).then(|| value.to_owned())
}

macro_rules! field {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new($pattern).expect(concat!("manifest pattern: ", stringify!($name)))
        });
    };
}

// A keyword whose value is no literal matches with no group, so a later
// keyword of the same name is never taken for it.
field!(SETUP_NAME, r#"\bname\s*=\s*(?:["']([^"']*)["'])?"#);
field!(SETUP_VERSION, r#"\bversion\s*=\s*(?:["']([^"']*)["'])?"#);
field!(GEM_NAME, r#"\.name\s*=\s*(?:["']([^"']*)["'])?"#);
field!(GEM_VERSION, r#"\.version\s*=\s*(?:["']([^"']*)["'])?"#);
field!(NUGET_ID, r"<(?:PackageId|id)>([^<]*)<");
field!(
    NUGET_VERSION,
    r"<(?:Version|VersionPrefix|version)>([^<]*)<"
);

#[cfg(test)]
mod tests;
