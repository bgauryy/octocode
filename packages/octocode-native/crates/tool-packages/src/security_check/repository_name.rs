//! The name of a package no registry confirms, so that an empty answer is one
//! about the package asked. A GitHub Action and a Swift package are
//! repositories, and people write them many ways; OSV and GitHub's database
//! match one spelling, letter case included, and answer any other with
//! nothing, as they answer a package with no advisory. [`named`] reads what was
//! written, and [`settle`] says whether an empty answer is of a name a source
//! has.
use super::Net;
use super::ecosystem::{self, Ecosystem};
use super::osv;
use super::repository::{self, RepoFailure, RepoRead, RepositoryId};
use super::source::{self, Confirmed};
use crate::artifact::{ArtifactError, bare};
use octocode_contract_types::ErrorCode;
use serde_json::{Value, json};

/// What a package row's `packageName` and `version` name.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Named {
    pub name: String,
    pub version: Option<String>,
    /// The path of an action inside its repository.
    pub path: Option<String>,
}

/// `name` and `version` as the sources key them. A registry reads its own
/// names and refuses what is none. Elsewhere `name@version` names both, and a
/// repository is named by its owner and name (an action) or its host besides (a
/// Swift package), however it is written. Text that names no repository, or
/// another version than `version`, is refused before anything is sent: asked as
/// given, it would read as a package with no advisory.
pub(super) fn named(
    ecosystem: Ecosystem,
    name: &str,
    version: Option<&str>,
) -> Result<Named, ArtifactError> {
    let as_given = |name: &str, version: Option<&str>| Named {
        name: name.to_owned(),
        version: version.map(str::to_owned),
        path: None,
    };
    if ecosystem::registry(ecosystem)?.is_some() {
        return Ok(as_given(name, version));
    }
    let name = name.trim();
    let (name, inline) = match name.rsplit_once('@') {
        // The `@` of `git@host:…` and of a URL's user is no version's.
        Some((left, right))
            if !left.is_empty() && (!is_repository(ecosystem) || located(left).is_some()) =>
        {
            // A workflow writes the version a hash stands for after it, as a
            // comment.
            (left, right.split('#').next().map(str::trim))
        }
        _ => (name, None),
    };
    let version = match (inline.filter(|inline| !inline.is_empty()), version) {
        (Some(inline), Some(version)) if bare(inline) != bare(version) => {
            return Err(ArtifactError::new(
                ErrorCode::InvalidInput,
                format!(
                    "packageName names version {inline} and version names {version}. Not checked; nothing was sent. Send one of them."
                ),
            ));
        }
        (Some(inline), None) => Some(inline),
        (_, version) => version,
    };
    if !is_repository(ecosystem) {
        return Ok(as_given(name, version));
    }
    let Some((id, path)) = located(name)
        .filter(|(id, _)| id.on_github() || ecosystem == Ecosystem::SwiftUrl && !id.is_github())
    else {
        return Err(ArtifactError::new(
            ErrorCode::InvalidInput,
            format!(
                "{name} names no {}. Not checked; nothing was sent.",
                match ecosystem {
                    Ecosystem::SwiftUrl =>
                        "Swift package repository: use its host, owner and name, as in github.com/owner/repo",
                    _ =>
                        "repository of a GitHub Action: use owner/repo, as a workflow's uses does (a local ./path and a docker:// image are no repository)",
                }
            ),
        ));
    };
    Ok(Named {
        name: match ecosystem {
            Ecosystem::SwiftUrl => format!("{}/{}/{}", id.host, id.owner, id.name),
            _ => format!("{}/{}", id.owner, id.name),
        },
        path: path.filter(|_| ecosystem == Ecosystem::GitHubActions),
        version: version.map(str::to_owned),
    })
}

/// Whether a package of `ecosystem` is a repository.
fn is_repository(ecosystem: Ecosystem) -> bool {
    matches!(ecosystem, Ecosystem::GitHubActions | Ecosystem::SwiftUrl)
}

/// The repository `text` names and the path inside it. GitHub's repositories
/// are two names deep; another host may nest its owners.
fn located(text: &str) -> Option<(RepositoryId, Option<String>)> {
    let whole = RepositoryId::of(text)?;
    if !whole.is_github() {
        return Some((whole, None));
    }
    let full = format!("{}/{}", whole.owner, whole.name);
    let mut parts = full.splitn(3, '/');
    let (owner, name) = (parts.next()?, parts.next()?);
    Some((
        RepositoryId {
            host: whole.host,
            owner: owner.to_owned(),
            name: name.strip_suffix(".git").unwrap_or(name).to_owned(),
        },
        parts.next().map(str::to_owned),
    ))
}

/// The GitHub repository the package `name` is, as its owner and name.
pub(super) fn on_github(ecosystem: Ecosystem, name: &str) -> Option<(String, String)> {
    is_repository(ecosystem)
        .then(|| located(name))
        .flatten()
        .filter(|(id, _)| id.on_github())
        .map(|(id, _)| (id.owner, id.name))
}

/// What an empty answer is an answer about.
pub(super) enum Settled {
    /// The name as asked is one a source has: none known is the answer.
    Known,
    /// GitHub spells the repository `name`; `moved`: it was renamed to that.
    Spelled { name: String, moved: bool },
    /// GitHub shows this call no such repository.
    Missing,
    /// Nothing says whether the name exists.
    Unmatched(Unmatched),
}

/// A name no source could match: an empty answer proves nothing about it.
pub(super) struct Unmatched {
    /// GitHub's failed read of the repository and its source status; `None`:
    /// the package is no repository of GitHub, so nothing could be read.
    unread: Option<(RepoFailure, &'static str)>,
}

/// Whether the name OSV lists nothing under is one a source has. OSV itself
/// says so when it lists the name at any version, which costs no more than the
/// query; only a repository it does not list is read on GitHub, once, for the
/// spelling both sources match.
pub(super) async fn settle(confirmed: &Confirmed, net: &Net<'_>) -> Result<Settled, ArtifactError> {
    if source::names_release(confirmed, net).await? {
        return Ok(Settled::Known);
    }
    let Some((owner, repo)) = on_github(confirmed.ecosystem, &confirmed.name) else {
        return Ok(Settled::Unmatched(Unmatched { unread: None }));
    };
    let (read, status) = repository::read_github(&owner, &repo, net).await;
    let (facts, moved) = match read {
        RepoRead::Found(facts) => (facts, false),
        RepoRead::Moved(facts) => (facts, true),
        RepoRead::Missing => return Ok(Settled::Missing),
        RepoRead::Failed(failure) => {
            return Ok(Settled::Unmatched(Unmatched {
                unread: Some((failure, status)),
            }));
        }
    };
    if (&facts.owner, &facts.name) == (&owner, &repo) {
        return Ok(Settled::Known);
    }
    let spelled = format!("{}/{}", facts.owner, facts.name);
    Ok(Settled::Spelled {
        name: match ecosystem_host(confirmed) {
            Some(host) => format!("{host}/{spelled}"),
            None => spelled,
        },
        moved,
    })
}

/// The host a name of `confirmed`'s ecosystem leads with.
fn ecosystem_host(confirmed: &Confirmed) -> Option<&str> {
    (confirmed.ecosystem == Ecosystem::SwiftUrl)
        .then(|| confirmed.name.split('/').next())
        .flatten()
}

/// The failed lookup of a repository GitHub does not show.
pub(super) fn missing(confirmed: &Confirmed) -> ArtifactError {
    let mut error = ArtifactError::new(
        ErrorCode::NotFound,
        format!(
            "GitHub shows this call no repository {}, and OSV lists no advisory under this name: it is misspelt, removed or private, and was not checked.",
            confirmed.name
        ),
    )
    .with_status(404);
    error.hints = vec!["Check the name and ecosystem as the manifest spells them.".to_owned()];
    error
}

impl Unmatched {
    /// Why nothing tells a package with no advisory from a name OSV does not
    /// know.
    pub(super) fn why(&self) -> &'static str {
        match self.unread {
            Some(_) => "GitHub, which knows the repository's own spelling, was not read",
            None => "no registry is read for this ecosystem to tell them apart",
        }
    }

    /// The row's sources cover no such name: none of them says none known, the
    /// row lists no advisories as checked, and a GitHub read that failed is
    /// the failed source with its reason.
    pub(super) fn apply(&self, data: &mut Value, today: &str) {
        for entry in data["sources"].as_array_mut().into_iter().flatten() {
            if entry["status"] == "noneKnown" {
                entry["status"] = json!("notCovered");
                entry["why"] =
                    json!("It answers a name it does not know like one with no advisory.");
            }
        }
        if let Some(row) = data.as_object_mut() {
            row.shift_remove("advisories");
        }
        let Some((failure, status)) = &self.unread else {
            return;
        };
        let why = source::unread_because("The repository's own spelling was not read", failure);
        let entry = json!({
            "source": "github", "status": status, "observedAt": today,
            "errorCode": failure.code, "why": why,
        });
        if let Some(sources) = data["sources"].as_array_mut() {
            match sources.iter_mut().find(|known| known["source"] == "github") {
                // Its database's part, a failure too or an answer about no
                // known name, gives way to the read that decides.
                Some(known) if known["status"] == "notCovered" => *known = entry,
                Some(known) => source::note_failure(known, failure.code, &why),
                None => sources.push(entry),
            }
        }
        source::state_refusal(data, failure);
        source::source_failed(data, &[]);
    }
}

/// The names OSV may file a package's records under: its own, and an action's
/// `path` in the repository, which OSV writes after the name or as the URL of
/// both.
pub(super) fn filed_under(name: &str, path: Option<&str>) -> Vec<String> {
    let mut names = vec![name.to_owned()];
    if let Some(path) = path {
        names.push(format!("{name}/{path}"));
        names.push(format!("https://github.com/{name}/{path}"));
    }
    names
}

/// `confirmed`'s name as the next page's `packageName`: an action's path is
/// part of what was asked.
pub(super) fn carried(confirmed: &Confirmed) -> String {
    match &confirmed.path {
        Some(path) => format!("{}/{path}", confirmed.name),
        None => confirmed.name.clone(),
    }
}

/// The read that tells which release a ref is, for a `requested` version that
/// names no one release of a GitHub repository: a whole commit hash is
/// checked as the commit, and any other ref is listed with the tags it starts.
/// The row gives no verdict on it, so it keeps the call.
pub(super) fn offer_ref(data: &mut Value, confirmed: &Confirmed, requested: &str) {
    use octocode_runtime_base::id::ToolId;
    use octocode_runtime_base::response::result::Continuation;
    let Some((owner, repo)) = on_github(confirmed.ecosystem, &confirmed.name) else {
        return;
    };
    let mut row = serde_json::Map::new();
    let tool = if super::url_source::is_full_hash(requested) {
        row.insert("operation".into(), json!("commit"));
        row.insert("ref".into(), json!(requested));
        ToolId::SecurityCheck
    } else {
        row.insert("operation".into(), json!("refs"));
        // An operator or a wildcard is a version's grammar, not a ref's.
        if requested.starts_with(|c: char| c.is_ascii_alphanumeric())
            && requested
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._/+-".contains(c))
        {
            row.insert("ref".into(), json!(format!("{requested}*")));
        }
        ToolId::GhStructure
    };
    repository::name_in(&mut row, &owner, &repo);
    data["calls"]["resolveRef"] = Continuation::related_input(tool, json!({ "queries": [row] }))
        .required()
        .build();
}

/// The version an upgrade to a record's own `fix` is checked at.
pub(super) fn checked_at(ecosystem: Ecosystem, fix: &str) -> Result<String, ArtifactError> {
    Ok(if ecosystem::osv_orders_versions(ecosystem)? {
        fix.to_owned()
    } else {
        osv::whole(fix).unwrap_or_else(|| fix.to_owned())
    })
}
