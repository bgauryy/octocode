//! The `include` globs of the GitHub tools: the local walks' one glob
//! dialect ([`octocode_engine::search::glob`]), compiled by the same code,
//! over paths relative to a base (a listing's `path`, else the repository
//! root). A glob without a `/` matches a name at any depth; one with a `/`
//! matches the path below the base.
use octocode_engine::search::glob::Globs;
use std::path::Path;

/// A base no repository path names: the globs compile against it and every
/// candidate is joined to it, so no file system is read.
const BASE: &str = "/octocode-include-base";

/// An `include` glob that does not compile; the message names it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct IncludeGlobError(String);

impl std::fmt::Display for IncludeGlobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for IncludeGlobError {}

/// `include` globs (ORed) over base-relative paths.
pub(crate) struct IncludeGlobs {
    globs: Globs,
    /// The globs that name a folder (a trailing `/`), when there are any.
    folders: Option<Globs>,
    /// The globs as written, for [`Self::reaches`].
    sources: Vec<String>,
}

impl IncludeGlobs {
    /// The compiled globs; the error names the glob that does not compile.
    pub(crate) fn new<'a>(
        globs: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, IncludeGlobError> {
        let mut globs = globs.into_iter().map(str::to_owned).collect::<Vec<_>>();
        let compiled = |globs: &[String]| {
            octocode_engine::search::glob::compile(Path::new(BASE), globs, &[])
                .map_err(|error| IncludeGlobError(error.to_string()))
        };
        let all = compiled(&globs)?;
        let sources = globs.clone();
        globs.retain(|glob| glob.ends_with('/'));
        Ok(Self {
            globs: all,
            folders: (!globs.is_empty()).then(|| compiled(&globs)).transpose()?,
            sources,
        })
    }

    /// Whether a glob keeps `relative` (a `/`-separated path below the base),
    /// an entry of a listing that holds its folders too.
    pub(crate) fn matches(&self, relative: &str, is_dir: bool) -> bool {
        self.globs.includes(&Path::new(BASE).join(relative), is_dir)
    }

    /// Whether a glob can keep something below the folder `relative` (a
    /// `/`-separated path below the base): a glob without a `/` names entries
    /// at any depth, one with a `/` must agree with the folder's segments
    /// and name something deeper. Unsure (a `**`, a brace) reads as reaching.
    pub(crate) fn reaches(&self, relative: &str) -> bool {
        let folder: Vec<&str> = relative.split('/').collect();
        self.sources.iter().any(|glob| glob_reaches(glob, &folder))
    }

    /// Whether a glob keeps the file `relative` of a list that holds files
    /// alone (a change's files): as [`Self::matches`], and by a glob that
    /// names a folder above it, which could keep nothing there otherwise.
    pub(crate) fn matches_file(&self, relative: &str) -> bool {
        self.matches(relative, false)
            || self.folders.as_ref().is_some_and(|folders| {
                Path::new(relative)
                    .ancestors()
                    .skip(1)
                    .filter(|folder| !folder.as_os_str().is_empty())
                    .any(|folder| folders.includes(&Path::new(BASE).join(folder), true))
            })
    }
}

fn glob_reaches(glob: &str, folder: &[&str]) -> bool {
    let glob = glob.trim_start_matches('!');
    let anchored = glob.trim_end_matches('/');
    if anchored.contains('{')
        || !anchored.trim_start_matches('/').contains('/') && !glob.starts_with('/')
    {
        return true;
    }
    let segments: Vec<&str> = anchored.trim_start_matches('/').split('/').collect();
    for (at, name) in folder.iter().enumerate() {
        match segments.get(at) {
            None => return false,
            Some(&"**") => return true,
            Some(segment) => {
                let agrees =
                    IncludeGlobs::new([*segment]).map_or(true, |one| one.matches(name, true));
                if !agrees {
                    return false;
                }
            }
        }
    }
    segments.len() > folder.len()
}

#[cfg(test)]
pub(crate) mod tests;
