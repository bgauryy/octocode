//! Go: pkg.go.dev module and package lookups, the module proxy's `go.mod`
//! and release commit, and token-paged discovery.
use super::http::{JSON, RegistryClient};
use super::util::{
    commit_sha, coordinate_path, endpoint, object_for, parse_url, release_time, repository_url,
    required, rows, string, total,
};
use super::versions::VersionSpec;
use super::{ArtifactError, ArtifactItem, ArtifactProviderPage, ArtifactProviderState};
use crate::artifact::query::artifact_search_query;
use octocode_contract_types::{ArtifactSearchQuery, ArtifactType, ErrorCode};
use octocode_io::retry::classify_status;
use serde_json::Value;

mod retract;
mod retraction;
mod search;
mod source;

use retraction::{Retracted, go_mod_text, go_retraction};
pub(super) use search::GO_SEARCH_CAP;
use search::{go_cursor, go_page_key, go_search, go_token, go_walk};
use source::{
    go_module_directory, go_pseudo_commit, go_source_ref, go_vanity_directory, major_directory,
};

/// An exact Go module or package lookup on pkg.go.dev, pinned to
/// `query.version()` when one is given.
async fn go_exact(
    name: &str,
    query: &ArtifactSearchQuery,
    client: &RegistryClient<'_>,
) -> Result<ArtifactProviderPage, ArtifactError> {
    let path = coordinate_path(name);
    let version = go_version(artifact_search_query::version(query))?;
    let lookup = |kind: &str| {
        endpoint(
            &format!("https://pkg.go.dev/v1/{kind}/{path}"),
            &[("version", version.clone())],
        )
    };
    // pkg.go.dev answers a package path on the module endpoint with HTTP 400
    // ("is a package, not a module") rather than 404; either sends the
    // lookup to the package endpoint.
    let (mut response, rejected) = match client
        .json(ArtifactType::Go, lookup("module")?, true, None, None, JSON)
        .await
    {
        Ok(response) => (response, None),
        Err(error) if error.status == Some(400) => (None, Some(error)),
        Err(error) => return Err(error),
    };
    let mut is_package = false;
    if response.is_none() {
        response = client
            .json(ArtifactType::Go, lookup("package")?, true, None, None, JSON)
            .await?;
        is_package = true;
        // Neither endpoint knows the path: the module rejection names why.
        if response.is_none()
            && let Some(rejected) = rejected
        {
            return Err(rejected);
        }
    }
    // A pinned lookup answers with that version or not at all.
    let response = response.filter(|row| {
        version
            .as_deref()
            .is_none_or(|version| row.get("version").and_then(Value::as_str) == Some(version))
    });
    // A pseudo-version names a commit no tag holds: pkg.go.dev indexes only
    // some, and the module proxy serves every valid one.
    let response = match (response, version.as_deref()) {
        (None, Some(pinned)) if is_pseudo_version(pinned) => {
            match pseudo_release(&path, pinned, client).await? {
                Some((row, package)) => {
                    is_package = package;
                    Some(row)
                }
                None => None,
            }
        }
        (response, _) => response,
    };
    let Some(response) = response else {
        // A pinned version the module does not publish is not an
        // unknown module: name the nearest published versions.
        if let Some(version) = version.as_deref() {
            let versions_url = parse_url(&format!("https://pkg.go.dev/v1/versions/{path}"))?;
            if let Some(listing) = client
                .json(ArtifactType::Go, versions_url, true, None, None, JSON)
                .await?
            {
                let listed = listing
                    .get("items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|item| string(item.get("version")))
                    .collect::<Vec<_>>();
                // Ranked as plain versions, named as Go spells them.
                let bare = |spelled: &str| spelled.trim_start_matches('v').to_owned();
                let published = listed
                    .iter()
                    .map(|spelled| bare(spelled))
                    .collect::<Vec<_>>();
                if !published.is_empty() {
                    let mut error = super::versions::version_not_found(
                        ArtifactType::Go,
                        name,
                        artifact_search_query::version(query).unwrap_or(version),
                        &published,
                    );
                    for nearest in &mut error.nearest {
                        if let Some(spelled) =
                            listed.iter().find(|spelled| bare(spelled) == *nearest)
                        {
                            nearest.clone_from(spelled);
                        }
                    }
                    return Err(error);
                }
            }
        }
        return Ok(ArtifactProviderPage::empty(Some(0)));
    };
    let row = object_for(&response, ArtifactType::Go)?;
    let returned = required(row.get("path"), ArtifactType::Go)?;
    let mut artifact = ArtifactItem::new(
        ArtifactType::Go,
        returned.clone(),
        format!("https://pkg.go.dev/{}", coordinate_path(&returned)),
    );
    artifact.version = string(row.get("version"));
    artifact.description = string(row.get("synopsis"));
    // The version's commit time is its release date on pkg.go.dev.
    artifact.published_at = release_time(row.get("commitTime"));
    artifact.repository = repository_url(row.get("repoUrl"));
    artifact.module_path = if is_package {
        string(row.get("modulePath"))
    } else {
        Some(returned.clone())
    };
    artifact.package_path = is_package.then_some(returned);
    // A pseudo-version's commit is the ref as the registry wrote it; a
    // release's tag, spelled by the go command's rule, is checked below and
    // read at the commit it names.
    let spelled = go_source_ref(&artifact);
    artifact.source_ref = go_pseudo_commit(&artifact);
    let tag_prefix = go_module_directory(&artifact);
    if artifact.repository_directory.is_none() {
        artifact.repository_directory =
            tag_prefix.clone().filter(|directory| !directory.is_empty());
    }
    // A vanity module path (`go.opentelemetry.io/otel`) does not name its
    // repository directory or tag, and a package inside a module has no
    // repository on pkg.go.dev; the module proxy records the repository, the
    // commit the version was built from, the tag it read, and the directory
    // inside the repo.
    // The proxy's commit when it read a tag: that tag is checked upstream
    // below, and the commit stays the registry's claim when it cannot be.
    let mut proxy_tagged = None;
    if spelled.is_none()
        && let (Some(module), Some(version)) =
            (artifact.module_path.clone(), artifact.version.clone())
    {
        let info = parse_url(&format!(
            "https://proxy.golang.org/{}/@v/{}.info",
            go_proxy_escape(&module),
            super::util::encode_component(&version)
        ))?;
        // The proxy is a lead source only: its failure leaves the lookup.
        if let Some(origin) = client
            .json(ArtifactType::Go, info, true, None, None, JSON)
            .await
            .ok()
            .flatten()
            .as_ref()
            .and_then(|info| info.get("Origin"))
        {
            // The URL the go command fetched the module from is the
            // repository git clones; a page pkg.go.dev names off GitHub
            // (`cs.opensource.google/go/x/text`) is only for browsing.
            let fetched = repository_url(origin.get("URL"));
            let browsed_off_github = artifact
                .repository
                .as_deref()
                .is_some_and(|page| super::util::github_slug(page).is_none());
            if artifact.repository.is_none() || (browsed_off_github && fetched.is_some()) {
                artifact.repository = fetched;
            }
            let commit = commit_sha(origin.get("Hash"));
            let tagged = origin
                .get("Ref")
                .and_then(Value::as_str)
                .is_some_and(|reference| reference.starts_with("refs/tags/"));
            if tagged && artifact.repository.is_some() {
                proxy_tagged = commit;
            } else {
                artifact.source_ref = commit;
            }
            if artifact.repository_directory.is_none() {
                artifact.repository_directory = string(origin.get("Subdir"))
                    .filter(|dir| !dir.is_empty())
                    .or_else(|| go_module_directory(&artifact).filter(|dir| !dir.is_empty()));
            }
        }
    }
    let tag_prefix = tag_prefix.or_else(|| go_module_directory(&artifact));
    // Neither the path nor the proxy named a ref: the upstream release tag of
    // the version pins the source, spelled the way the go command spells it
    // for the module's place in its repository.
    if artifact.source_ref.is_none()
        && let Some(version) = artifact.version.clone()
    {
        let directory = artifact
            .repository_directory
            .clone()
            .or_else(|| go_vanity_directory(&artifact));
        super::release_ref::pin_go_release_tag(
            &mut artifact,
            directory.as_deref(),
            &version,
            spelled.or_else(|| proxy_tagged.clone()),
            client,
        )
        .await;
        if let Some(built) = proxy_tagged {
            proxy_commit_against_tag(&mut artifact, &version, built);
        }
    }
    // A `/vN` module may sit in its repository's `vN` directory rather than
    // at its tag prefix: the tree at the pinned ref says which, read beside
    // the version's `go.mod`.
    let tag_prefix = tag_prefix
        .or_else(|| artifact.repository_directory.clone())
        .or_else(|| go_vanity_directory(&artifact));
    let (go_mod, placed) = tokio::join!(
        go_mod_text(&artifact, client),
        major_directory(&artifact, tag_prefix.as_deref(), client)
    );
    match placed {
        Some(Ok(directory)) => artifact.repository_directory = Some(directory),
        Some(Err(disclosure)) => artifact.disclosures.push(disclosure),
        None => {}
    }
    artifact.dependencies = go_mod.as_deref().map(go_requirements);
    if artifact.deprecated.is_none() {
        artifact.deprecated = go_mod.as_deref().and_then(go_deprecation);
    }
    // A module retracts versions in the `go.mod` of a later one: a version
    // the caller named may be one of them. The unversioned lookup answers
    // the latest release, which no retraction can name.
    if version.is_some() {
        match go_retraction(&artifact, go_mod.as_deref(), client).await? {
            Retracted::Yes(retraction) => artifact.retraction = Some(retraction),
            Retracted::No => {}
            Retracted::Unchecked(why) => artifact.disclosures.push(format!(
                "{} {}: retraction unchecked, {why}; a retracted version would not show here.",
                artifact.package_name,
                artifact.version.as_deref().unwrap_or_default()
            )),
        }
    }
    drop_restated_go_paths(&mut artifact);
    Ok(ArtifactProviderPage::single(artifact))
}

/// Settles the module proxy's commit against the upstream tag check: no tag
/// found keeps the proxy's commit as the registry's claim; a tag naming
/// another commit is said on the row.
fn proxy_commit_against_tag(artifact: &mut ArtifactItem, version: &str, built: String) {
    if !artifact.source_tag {
        if artifact.source_ref.is_none() {
            artifact.source_ref = Some(built);
        }
        return;
    }
    if artifact.source_ref.as_deref() != Some(built.as_str()) {
        artifact.disclosures.push(format!(
            "{} {version}: the module proxy built this version from commit {built}, but tag {} names {}; the source is read at the tag.",
            artifact.package_name,
            artifact.release_tag.as_deref().unwrap_or_default(),
            artifact.source_ref.as_deref().unwrap_or_default()
        ));
    }
}

/// The `// Deprecated:` paragraph of a `go.mod`'s module comment: the comment
/// block right above the `module` directive, or the comment after it on its
/// line, as the go command reads it.
fn go_deprecation(go_mod: &str) -> Option<String> {
    let lines = go_mod.lines().map(str::trim).collect::<Vec<_>>();
    let at = lines
        .iter()
        .position(|line| line.starts_with("module ") || line.starts_with("module\t"))?;
    let above = lines[..at]
        .iter()
        .rev()
        .take_while(|line| line.starts_with("//"))
        .collect::<Vec<_>>();
    let trailing = lines[at].split_once("//").map(|(_, comment)| comment);
    let comment = above
        .into_iter()
        .rev()
        .map(|line| line.trim_start_matches('/').trim())
        .chain(trailing.map(str::trim))
        .collect::<Vec<_>>();
    let start = comment
        .iter()
        .position(|line| line.starts_with("Deprecated:"))?;
    let paragraph = comment[start..]
        .iter()
        .take_while(|line| !line.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    let message = paragraph.trim_start_matches("Deprecated:").trim();
    Some(if message.is_empty() {
        "Deprecated.".to_owned()
    } else {
        message.to_owned()
    })
}

/// `require` directives of a `go.mod` as `module version`, in file order:
/// the module's own imports, so `// indirect` requirements are left out.
fn go_requirements(go_mod: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_block = false;
    for line in go_mod.lines() {
        let (code, comment) = line.split_once("//").unwrap_or((line, ""));
        let code = code.trim();
        let requirement = if in_block {
            if code == ")" {
                in_block = false;
                continue;
            }
            code
        } else {
            let Some(rest) = code
                .strip_prefix("require")
                .filter(|rest| rest.starts_with([' ', '\t', '(']))
            else {
                continue;
            };
            let rest = rest.trim();
            if rest == "(" {
                in_block = true;
                continue;
            }
            rest
        };
        let mut fields = requirement.split_whitespace();
        if let (Some(module), Some(version), None) = (fields.next(), fields.next(), fields.next())
            && !comment.trim_start().starts_with("indirect")
        {
            found.push(format!("{module} {version}"));
        }
    }
    found
}

/// A Go module or package path equal to the row's name restates it; a
/// package inside a module keeps its module path. Dropped once the row is
/// built (the source-ref lookups read the module path).
fn drop_restated_go_paths(artifact: &mut ArtifactItem) {
    if artifact.package_path.as_deref() == Some(artifact.package_name.as_str()) {
        artifact.package_path = None;
    }
    if artifact.module_path.as_deref() == Some(artifact.package_name.as_str()) {
        artifact.module_path = None;
    }
}

pub(crate) async fn go(
    query: &ArtifactSearchQuery,
    state: &ArtifactProviderState,
    client: &RegistryClient<'_>,
) -> Result<ArtifactProviderPage, ArtifactError> {
    if let Some(name) = artifact_search_query::package_name(query) {
        return go_exact(name, query, client).await;
    }
    // pkg.go.dev pages by opaque token only: page N follows the tokens of
    // the N-1 pages before it, each the same size, so pages tile the list.
    // Each next page's `cursor` carries the token that starts it, so
    // following `nextPage` reads one page with no server-side state. A page
    // without a usable cursor follows the token chain from page one.
    let page = state.page.unwrap_or(1);
    let supplied = state
        .token
        .as_deref()
        .and_then(|cursor| go_token(&go_page_key(query, page), cursor))
        .filter(|_| page > 1);
    let served = match supplied {
        // A token the registry no longer honors (a 4xx that is no access,
        // rate-limit or timeout answer) falls back to the walk, which
        // reaches the same rows.
        Some(token) => match go_search(query, Some(token.to_owned()), client).await {
            Err(error)
                if error.status.is_some_and(|status| {
                    matches!(status, 400..=499)
                        && status != 401
                        && status != 403
                        && !classify_status(status).is_retryable()
                }) =>
            {
                None
            }
            other => Some(other?),
        },
        None => None,
    };
    let data = match served {
        Some(data) => data,
        None => match go_walk(query, page, client).await? {
            (data, true) => data,
            (end, false) => return Ok(ArtifactProviderPage::empty(total(end.get("total")))),
        },
    };
    let data = &data;
    // pkg.go.dev answers a search with no match as `items: null`.
    let Some(items) = data.get("items").filter(|items| !items.is_null()) else {
        return Ok(ArtifactProviderPage::empty(total(data.get("total"))));
    };
    let artifacts = rows(items, ArtifactType::Go)?
        .iter()
        .map(|value| {
            let row = object_for(value, ArtifactType::Go)?;
            let name = required(row.get("packagePath"), ArtifactType::Go)?;
            let mut artifact = ArtifactItem::new(
                ArtifactType::Go,
                name.clone(),
                format!("https://pkg.go.dev/{}", coordinate_path(&name)),
            );
            artifact.module_path = string(row.get("modulePath"));
            // Search names no repository; a module on GitHub is its own.
            artifact.repository = artifact
                .module_path
                .as_deref()
                .and_then(super::util::github_repository);
            artifact.package_path = Some(name);
            artifact.version = string(row.get("version"));
            artifact.description = string(row.get("synopsis"));
            drop_restated_go_paths(&mut artifact);
            Ok(artifact)
        })
        .collect::<Result<Vec<_>, ArtifactError>>()?;
    Ok(ArtifactProviderPage {
        artifacts,
        next_state: string(data.get("nextPageToken")).map(|token| ArtifactProviderState {
            page: Some(page + 1),
            token: Some(go_cursor(&go_page_key(query, page + 1), &token)),
            ..Default::default()
        }),
        // A total at the cap is a lower bound, not a count: unknown.
        total: total(data.get("total")).filter(|&total| total < GO_SEARCH_CAP),
        terminal_limit: None,
        registry: None,
        any_keyword_total: None,
    })
}

/// A module path in the module proxy's case encoding: each upper-case letter
/// becomes `!` plus its lower-case form; segments are URL-encoded.
fn go_proxy_escape(module: &str) -> String {
    let folded = module
        .chars()
        .flat_map(|c| {
            if c.is_ascii_uppercase() {
                vec!['!', c.to_ascii_lowercase()]
            } else {
                vec![c]
            }
        })
        .collect::<String>();
    coordinate_path(&folded)
}

/// The pkg.go.dev `version` of a Go lookup: `None` for the latest release
/// (no version, or `latest`), the `v`-prefixed exact version otherwise.
/// Ranges and other tags need a module version list: not supported.
/// Whether `version` has a Go pseudo-version's form
/// (`vX.0.0-yyyymmddhhmmss-abcdefabcdef`, or the same stamp after a `-pre.0.`
/// or `-0.` base): a 14-digit UTC time and a 12-digit commit prefix.
fn is_pseudo_version(version: &str) -> bool {
    let version = version.strip_suffix("+incompatible").unwrap_or(version);
    version
        .rsplit_once('-')
        .and_then(|(head, hash)| {
            let stamp = head.get(head.len().checked_sub(15)?..)?;
            Some(
                hash.len() == 12
                    && hash.bytes().all(|b| b.is_ascii_hexdigit())
                    && stamp.starts_with(['-', '.'])
                    && stamp.bytes().skip(1).all(|b| b.is_ascii_digit()),
            )
        })
        .unwrap_or(false)
}

/// The row of `pinned`, a pseudo-version of the module `path` names (or the
/// module of the package it names), when the module proxy serves it: the
/// unpinned row with that version and its commit time. `None`: the module is
/// unknown, or the proxy serves no such version.
async fn pseudo_release(
    path: &str,
    pinned: &str,
    client: &RegistryClient<'_>,
) -> Result<Option<(Value, bool)>, ArtifactError> {
    let unpinned = |kind: &str| parse_url(&format!("https://pkg.go.dev/v1/{kind}/{path}"));
    let (mut row, is_package) = match client
        .json(
            ArtifactType::Go,
            unpinned("module")?,
            true,
            None,
            None,
            JSON,
        )
        .await
    {
        Ok(Some(row)) => (row, false),
        Ok(None) => return Ok(None),
        Err(error) if error.status == Some(400) => {
            match client
                .json(
                    ArtifactType::Go,
                    unpinned("package")?,
                    true,
                    None,
                    None,
                    JSON,
                )
                .await?
            {
                Some(row) => (row, true),
                None => return Ok(None),
            }
        }
        Err(error) => return Err(error),
    };
    let module = string(row.get(if is_package { "modulePath" } else { "path" }));
    let Some(module) = module else {
        return Ok(None);
    };
    let info = parse_url(&format!(
        "https://proxy.golang.org/{}/@v/{}.info",
        go_proxy_escape(&module),
        super::util::encode_component(pinned)
    ))?;
    let Some(info) = client
        .json(ArtifactType::Go, info, true, None, None, JSON)
        .await?
    else {
        return Ok(None);
    };
    if info.get("Version").and_then(Value::as_str) != Some(pinned) {
        return Ok(None);
    }
    row["version"] = Value::String(pinned.to_owned());
    match info.get("Time") {
        Some(time) => row["commitTime"] = time.clone(),
        None => {
            if let Some(fields) = row.as_object_mut() {
                fields.shift_remove("commitTime");
            }
        }
    }
    Ok(Some((row, is_package)))
}

fn go_version(requested: Option<&str>) -> Result<Option<String>, ArtifactError> {
    match requested.map(VersionSpec::parse) {
        None => Ok(None),
        Some(VersionSpec::Tag(tag)) if tag == "latest" => Ok(None),
        Some(VersionSpec::Exact(version)) => Ok(Some(format!("v{version}"))),
        Some(VersionSpec::Tag(spec) | VersionSpec::Range(spec)) => Err(ArtifactError::new(
            ErrorCode::CapabilityUnavailable,
            format!("Go lookups take an exact version or latest, not \"{spec}\"."),
        )),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod discovery_tests;
