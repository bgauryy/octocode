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

/// `include` globs (ORed) over base-relative paths.
pub(crate) struct IncludeGlobs {
    globs: Globs,
    /// The globs that name a folder (a trailing `/`), when there are any.
    folders: Option<Globs>,
}

impl IncludeGlobs {
    /// The compiled globs; the error names the glob that does not compile.
    pub(crate) fn new<'a>(globs: impl IntoIterator<Item = &'a str>) -> Result<Self, String> {
        let mut globs = globs.into_iter().map(str::to_owned).collect::<Vec<_>>();
        let compiled = |globs: &[String]| {
            octocode_engine::search::glob::compile(Path::new(BASE), globs, &[])
                .map_err(|error| error.to_string())
        };
        let all = compiled(&globs)?;
        globs.retain(|glob| glob.ends_with('/'));
        Ok(Self {
            globs: all,
            folders: (!globs.is_empty()).then(|| compiled(&globs)).transpose()?,
        })
    }

    /// Whether a glob keeps `relative` (a `/`-separated path below the base),
    /// an entry of a listing that holds its folders too.
    pub(crate) fn matches(&self, relative: &str, is_dir: bool) -> bool {
        self.globs.includes(&Path::new(BASE).join(relative), is_dir)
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

/// The glob that keeps exactly the entry at `path` (below the base) and no
/// other: its characters read literally, and a path of one segment, which
/// would name an entry at any depth, is anchored with a leading `/` (so is
/// one a leading `!` or `#` would turn into a negation or a comment).
pub(crate) fn exact(path: &str) -> String {
    let literal = octocode_engine::search::glob::literal(path);
    if literal.contains('/') && !literal.starts_with(['!', '#']) {
        literal
    } else {
        format!("/{literal}")
    }
}

#[cfg(test)]
pub(crate) mod tests;
