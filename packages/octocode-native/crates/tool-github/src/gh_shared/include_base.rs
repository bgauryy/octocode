//! `include` globs are read below the listed or searched `path`, as on the
//! local tools: a glob that restates `path` matches nothing there. Both
//! GitHub tools that take `include` and `path` repair that one mistake here,
//! with one hint.

/// `include` globs asked relative to the listed path ([`rebase_include`]).
pub(crate) struct Rebased {
    /// Every glob, those that restated `path` without that prefix.
    pub(crate) globs: Vec<String>,
    /// The globs as written that restated `path`.
    pub(crate) restated: Vec<String>,
}

impl Rebased {
    /// What the reply tells about `root`, the path the globs restated.
    pub(crate) fn hint(&self, root: &str) -> String {
        let (verb, pronoun) = if self.restated.len() == 1 {
            ("restates", "it")
        } else {
            ("restate", "they")
        };
        format!(
            "include globs are relative to path `{root}`: {} {verb} it, so {pronoun} match{} nothing below it.",
            quoted(&self.restated),
            if self.restated.len() == 1 { "es" } else { "" },
        )
    }
}

/// The listed `path` (resolved) and the `include` globs asked relative to it,
/// when a glob restates `path`: a glob that starts with `path` itself matches
/// nothing below it. Such a glob loses that prefix (and one leading `/`); the
/// others stay as written. `None` when no glob restates `path`.
pub(crate) fn rebase_include(path: Option<&str>, include: &[&str]) -> Option<(String, Rebased)> {
    let root = path
        .and_then(|path| super::listing_path(path).ok())
        .filter(|root| !root.is_empty())?;
    let prefix = format!("{root}/");
    // `None` when the glob stands as written.
    let rebased = |glob: &str| {
        let bare = glob.strip_prefix('/').unwrap_or(glob);
        bare.strip_prefix(&prefix)
            .filter(|rest| !rest.is_empty())
            .map(str::to_owned)
    };
    if !include.iter().any(|glob| rebased(glob).is_some()) {
        return None;
    }
    let globs = include
        .iter()
        .map(|glob| rebased(glob).unwrap_or_else(|| (*glob).to_owned()))
        .collect();
    let restated = include
        .iter()
        .filter(|glob| rebased(glob).is_some())
        .map(|glob| (*glob).to_owned())
        .collect();
    Some((root, Rebased { globs, restated }))
}

/// `"a"`, `"b"`: the globs a hint names, as written.
pub(crate) fn quoted(globs: &[String]) -> String {
    globs
        .iter()
        .map(|glob| format!("{glob:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}
