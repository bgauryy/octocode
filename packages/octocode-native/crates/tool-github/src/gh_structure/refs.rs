//! `operation:"refs"` (branches and tags) and `operation:"languages"`.
use super::*;
use octocode_github::{NamedRef, RefMatch, TagRef};

/// The default branch and one page of the repository's tags, ordered newest
/// version first ([`super::tag_order`]), and branches, in name order, each by
/// its name alone: every read takes a name as `ref` and returns its commit,
/// so a listing reads no tag's commit. Both lists are read whole, so the
/// first page states each one's size (`summary`), and a page lists them
/// interleaved ([`merged`]) from its row offset, as many as the row's share
/// of the response page holds ([`crate::gh_shared::search::fit_rows`]), at most
/// `limit` of each. A listing resolves no ref, so it states no `commitSha`:
/// one beside the tags would read as theirs. With `ref`,
/// return only that ref's commit and `refKind`; with a glob `ref`
/// ([`ref_pattern`], `"*"` for every ref), the listing of the tags and
/// branches it matches, each `"<name> <commitSha>"` with the commit it names
/// (an annotated tag's target, every one on the page read together).
pub(super) async fn refs(
    provider: &GitHubProvider,
    query: &GhStructureQueryRefs,
    context: &RequestContext,
    window: Option<usize>,
) -> Result<ToolData, ProviderError> {
    let (owner, repo) = (query.owner.as_str(), query.repo.as_str());
    let pattern = query
        .ref_
        .as_deref()
        .map(|reference| ref_pattern(reference))
        .transpose()?
        .flatten();
    // One named ref resolves to its commit (gh `api git/ref/tags/X`), not a
    // page of every tag.
    if let Some(reference) = query.ref_.as_deref().filter(|_| pattern.is_none()) {
        let sha = match provider
            .resolve_reference(owner, repo, Some(reference), context)
            .await
        {
            Ok(sha) => sha,
            Err(error) => {
                // The failure names a renamed repository as it is now.
                let renamed = crate::gh_shared::canonical_query(
                    provider,
                    query,
                    query.owner.as_str(),
                    query.repo.as_str(),
                    context,
                )
                .await
                .ok()
                .flatten();
                let at = renamed.as_ref().map_or(query, |(_, canonical)| canonical);
                return Err(super::traverse::missing_ref(
                    error,
                    at.owner.as_str(),
                    at.repo.as_str(),
                    reference,
                ));
            }
        };
        // A full SHA names itself: a commit, no ref lookup needed.
        let kind = if sha.eq_ignore_ascii_case(reference) {
            RefMatch::Commit
        } else {
            provider
                .transport
                .reference_kind(owner, repo, reference, &sha, context)
                .await?
        };
        let asked = query_row(query, &["rowOffset"]);
        let wanted = RefLists::of(&asked);
        let allowed = match kind {
            RefMatch::Branch => wanted.branches,
            RefMatch::Tag => wanted.tags,
            RefMatch::Commit => asked
                .get("refKinds")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty),
        };
        if !allowed {
            let mut empty = json!({ "owner": owner, "repo": repo });
            if wanted.tags {
                empty["tags"] = json!([]);
            }
            if wanted.branches {
                empty["branches"] = json!([]);
            }
            octocode_runtime_base::response::paging::push_warnings(
                &mut empty,
                [format!(
                    "ref {reference:?} resolved to a {}, which refKinds excludes.",
                    kind.as_str()
                )],
            );
            let mut unfiltered = asked;
            if let Some(row) = unfiltered.as_object_mut() {
                row.remove("ref");
            }
            empty["calls"]["listRefs"] =
                octocode_runtime_base::response::result::Continuation::related(
                    ToolId::GhStructure,
                    unfiltered,
                )
                .build();
            octocode_runtime_base::response::result::finish_calls(&mut empty);
            let mut output = ToolData::from(empty);
            output.status = Some("empty");
            return Ok(output);
        }
        let mut value =
            json!({ "owner": owner, "repo": repo, "commitSha": sha, "refKind": kind.as_str() });
        if let Some((warning, _)) = crate::gh_shared::canonical_query(
            provider,
            query,
            query.owner.as_str(),
            query.repo.as_str(),
            context,
        )
        .await?
        {
            push_warning_front(&mut value, warning);
        }
        return Ok(ToolData::from(value));
    }
    let start = query.row_offset.map_or(0, |offset| {
        octocode_engine::num::saturating_usize(offset.get())
    });
    let limit = query.limit.map_or(usize::MAX, |limit| {
        octocode_engine::num::saturating_usize(limit.get())
    });
    let transport = &provider.transport;
    // Copy the semantic request before adding the next saved page position.
    let asked = query_row(query, &["rowOffset"]);
    let wanted = RefLists::of(&asked);
    // A failed whole-list read remains a typed failure: substituting
    // GitHub's page order would change the cursor's ordering. A glob's
    // literal start is GitHub's to match: only refs that can match are read,
    // branches and tags alike.
    let prefix = match (&pattern, query.ref_.as_deref()) {
        (Some(_), Some(glob)) => literal_prefix(glob),
        _ => "",
    };
    let branches = async {
        if wanted.branches {
            transport
                .branch_refs(owner, repo, prefix, context)
                .await
                .map(Some)
        } else {
            Ok(None)
        }
    };
    let tags = async {
        if wanted.tags {
            transport
                .repository_tag_refs(owner, repo, prefix, context)
                .await
                .map(Some)
        } else {
            Ok(None)
        }
    };
    let (default_branch, branches, tags) = tokio::try_join!(
        default_branch(provider, owner, repo, context),
        branches,
        tags,
    )?;
    // The default branch's commit travels with the first page of an
    // unfiltered listing that reads branches: the page may not list the
    // default branch, and every default-branch read lands there. That
    // listing read every branch whole with its head commit, so the default
    // branch's commit is its row there and no request resolves `HEAD`; an
    // unborn default branch (an empty repository) has no row, and the
    // listing stays whole without it. A tags-only listing, a glob and a
    // later page state none.
    let default_sha = branches
        .as_deref()
        .filter(|_| pattern.is_none() && start == 0)
        .and_then(|all| all.iter().find(|branch| branch.name == default_branch))
        .map(|branch| branch.sha.clone());
    // The default-branch read named the canonical repository: leads use it,
    // and the tag order knows the repository's own tags by its name.
    let (renamed_warning, canonical) = crate::gh_shared::canonical_query(
        provider,
        query,
        query.owner.as_str(),
        query.repo.as_str(),
        context,
    )
    .await?
    .unzip();
    let query = canonical.as_ref().unwrap_or(query);
    let tags = tags.map(|mut refs| {
        if let Some(pattern) = &pattern {
            refs.retain(|tag| pattern.is_match(&tag.name));
        }
        newest_tags(refs, query.repo.as_str())
    });
    let branches = branches.map(|mut refs| {
        if let Some(pattern) = &pattern {
            refs.retain(|branch| pattern.is_match(&branch.name));
        }
        refs
    });
    let lists = RefRows {
        tags: tags.as_deref(),
        branches: branches.as_deref(),
    };
    let order = merged(lists.tag_count(), lists.branch_count());
    let start = start.min(order.len());
    let rest = &order[start..];
    let window = octocode_runtime_base::response::page_windows::row_window(window);
    let candidates = lists.candidates(rest, limit, window);
    // Only a glob listing states commits: the names of a plain listing cost
    // no read of each tag's commit. The page's tags are read together.
    let commits = if let (Some(tags), true) = (lists.tags, pattern.is_some()) {
        let read = rest[..candidates]
            .iter()
            .filter_map(|listed| match listed {
                Listed::Tag(at) => tags.get(*at).cloned(),
                Listed::Branch(_) => None,
            })
            .collect::<Vec<_>>();
        let shas = transport
            .tag_commits(query.owner.as_str(), query.repo.as_str(), &read, context)
            .await?;
        Some(
            read.into_iter()
                .zip(shas)
                .map(|(tag, sha)| (tag.name, sha))
                .collect::<std::collections::HashMap<_, _>>(),
        )
    } else {
        None
    };
    let page = RefPage {
        query,
        lists,
        order: &order,
        start,
        wanted,
        commits: commits.as_ref(),
        default_branch: &default_branch,
        default_sha: default_sha.as_deref(),
        renamed_warning: renamed_warning.as_deref(),
        glob: pattern.is_some(),
    };
    let mut value = crate::gh_shared::search::fit_rows(
        candidates,
        window,
        |shown| page.build(shown),
        |value| {
            octocode_runtime_base::response::read_share::published_row_chars(
                ToolId::GhStructure,
                value,
            )
        },
    );
    // A glob reads every ref, so an empty first page is the answer: the
    // empty status and the lists state it, and the listing without the glob
    // is the recovery. No warning restates them.
    let unmatched = pattern.is_some() && start == 0 && order.is_empty();
    if unmatched {
        let mut unfiltered = query_row(query, &["rowOffset"]);
        if let Some(row) = unfiltered.as_object_mut() {
            row.remove("ref");
        }
        value["calls"]["listRefs"] =
            octocode_runtime_base::response::result::Continuation::related(
                ToolId::GhStructure,
                unfiltered,
            )
            .build();
    }
    octocode_runtime_base::response::result::finish_calls(&mut value);
    let mut output = ToolData::from(value);
    if unmatched {
        output.status = Some("empty");
    }
    Ok(output)
}

/// One ref of a listing: its list and its place in that list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Listed {
    Tag(usize),
    Branch(usize),
}

/// The order a listing pages its refs in: the two lists interleaved, a tag
/// then a branch, until the shorter ends, so every page shows both lists
/// while both have refs left, newest tags and first branches first.
fn merged(tags: usize, branches: usize) -> Vec<Listed> {
    let mut order = Vec::with_capacity(tags + branches);
    for at in 0..tags.max(branches) {
        if at < tags {
            order.push(Listed::Tag(at));
        }
        if at < branches {
            order.push(Listed::Branch(at));
        }
    }
    order
}

/// The whole lists a refs listing pages: those the request reads.
#[derive(Clone, Copy)]
struct RefRows<'a> {
    tags: Option<&'a [TagRef]>,
    branches: Option<&'a [NamedRef]>,
}

impl RefRows<'_> {
    fn tag_count(&self) -> usize {
        self.tags.map_or(0, <[TagRef]>::len)
    }

    fn branch_count(&self) -> usize {
        self.branches.map_or(0, <[NamedRef]>::len)
    }

    fn name(&self, listed: Listed) -> &str {
        match listed {
            Listed::Tag(at) => self
                .tags
                .and_then(|tags| tags.get(at))
                .map_or("", |tag| &tag.name),
            Listed::Branch(at) => self
                .branches
                .and_then(|branches| branches.get(at))
                .map_or("", |branch| &branch.name),
        }
    }

    /// Refs from the start of `rest` a page may list: at most `limit` of
    /// each list, and through the first past `window` when each is priced
    /// at the least it can cost (its name as one JSON string).
    fn candidates(&self, rest: &[Listed], limit: usize, window: usize) -> usize {
        let (mut tags, mut branches, mut used) = (0usize, 0usize, 0usize);
        for (at, listed) in rest.iter().enumerate() {
            let count = match listed {
                Listed::Tag(_) => &mut tags,
                Listed::Branch(_) => &mut branches,
            };
            if *count == limit {
                return at;
            }
            *count += 1;
            used = used.saturating_add(
                octocode_engine::json_size::utf16_units(&json!(self.name(*listed))).unwrap_or(0)
                    + 1,
            );
            if used > window {
                return at + 1;
            }
        }
        rest.len()
    }
}

/// One refs page as the listing states it, built from the lists it read
/// with no request, so the page is fitted by building it.
struct RefPage<'a> {
    query: &'a GhStructureQueryRefs,
    lists: RefRows<'a>,
    order: &'a [Listed],
    start: usize,
    wanted: RefLists,
    /// A glob listing's tag commits by tag name (`None`: deleted since the
    /// list was read); `None` for a plain listing.
    commits: Option<&'a std::collections::HashMap<String, Option<String>>>,
    default_branch: &'a str,
    default_sha: Option<&'a str>,
    renamed_warning: Option<&'a str>,
    glob: bool,
}

impl RefPage<'_> {
    /// The row listing the `shown` refs from the page's start.
    fn build(&self, shown: usize) -> Value {
        let (owner, repo) = (self.query.owner.as_str(), self.query.repo.as_str());
        let mut value = json!({ "owner": owner, "repo": repo });
        let first = self.start == 0;
        // The default branch and the size of each list are facts of the
        // listing, stated on its first page: a later page lists only its
        // own refs.
        if first {
            value["defaultBranch"] = Value::from(self.default_branch);
            if let Some(sha) = self.default_sha {
                value["defaultBranchSha"] = Value::from(sha);
            }
            // Each list's size is stated once: a listing that pages the refs
            // of one list states it as `pagination.total`, and a list the
            // first page shows empty states its zero as `[]`. Two lists paged
            // together keep each size here (the page total is their sum).
            let paged = (self.start + shown) < self.order.len();
            let sizes = [
                (self.wanted.tags, "tagCount", self.lists.tag_count()),
                (
                    self.wanted.branches,
                    "branchCount",
                    self.lists.branch_count(),
                ),
            ];
            let summary = sizes
                .into_iter()
                .filter(|(wanted, _, count)| *wanted && *count > 0)
                .map(|(_, key, count)| (key.to_owned(), json!(count)))
                .collect::<serde_json::Map<_, _>>();
            if !summary.is_empty() && !(paged && summary.len() == 1) {
                value["summary"] = Value::Object(summary);
            }
        }
        let end = (self.start + shown).min(self.order.len());
        let (mut tags, mut branches) = (Vec::new(), Vec::new());
        let mut gone = Vec::new();
        for listed in &self.order[self.start..end] {
            match *listed {
                Listed::Tag(at) => {
                    let Some(tag) = self.lists.tags.and_then(|all| all.get(at)) else {
                        continue;
                    };
                    match self.commits {
                        // A tag deleted since the list was read names no
                        // commit to list. The sizes count it, so it is
                        // named here.
                        Some(commits) => match commits.get(&tag.name) {
                            Some(Some(sha)) => tags.push(json!(named_ref(&tag.name, sha))),
                            _ => gone.push(tag.name.as_str()),
                        },
                        None => tags.push(json!(tag.name)),
                    }
                }
                Listed::Branch(at) => {
                    let Some(branch) = self.lists.branches.and_then(|all| all.get(at)) else {
                        continue;
                    };
                    // Rows, never `{name: commitSha}`: a branch name is data,
                    // and in a JSON key the output secret gate reads
                    // `"…-token-x":"<sha>"` as a credential.
                    branches.push(if self.glob {
                        json!(named_ref(&branch.name, &branch.sha))
                    } else {
                        json!(branch.name)
                    });
                }
            }
        }
        // The first page states each list it reads, empty or not; a later
        // page only the lists it holds refs of.
        if self.wanted.tags && (first || !tags.is_empty()) {
            value["tags"] = Value::Array(tags);
        }
        if self.wanted.branches && (first || !branches.is_empty()) {
            value["branches"] = Value::Array(branches);
        }
        if !gone.is_empty() {
            octocode_runtime_base::response::paging::push_warnings(
                &mut value,
                [format!(
                    "Counted but not listed, since GitHub no longer has: {}.",
                    gone.join(", ")
                )],
            );
        }
        if let Some(warning) = self.renamed_warning {
            push_warning_front(&mut value, warning.to_owned());
        }
        let total = self.order.len();
        let more = end < total;
        let past_end = self.start > 0 && self.start >= total;
        if more || !first {
            value["pagination"] = octocode_runtime_base::response::pages::PageFacts::counted(
                self.start,
                end - self.start,
                total,
            )
            .out_of_range(past_end)
            .to_value();
        }
        // The central continuation store seals this private page position.
        if more
            && let Some(call) = octocode_runtime_base::response::collection::continued_page(
                ToolId::GhStructure,
                query_row(self.query, &["rowOffset"]),
                "rowOffset",
                end,
                &[],
            )
        {
            octocode_runtime_base::response::collection::insert_row_walk(
                &mut value,
                ToolId::GhStructure,
                call,
            );
        }
        value
    }
}

/// A `ref` holding a glob character (`*`, `?`, `[`) names no ref (git's
/// `check-ref-format` refuses each in a ref name): it selects the listed
/// tags and branches whose whole name it matches (`v4.*`, `release/*`), so
/// one release line is one call. `None`: a ref name, resolved to its commit.
fn ref_pattern(reference: &str) -> Result<Option<globset::GlobMatcher>, ProviderError> {
    if !reference.contains(['*', '?', '[']) {
        return Ok(None);
    }
    globset::GlobBuilder::new(reference)
        .literal_separator(false)
        .build()
        .map(|glob| Some(glob.compile_matcher()))
        .map_err(|error| {
            ProviderError::new(
                octocode_github::ProviderErrorKind::Validation,
                format!("ref {reference:?} is neither a ref name nor a valid glob: {error}"),
            )
        })
}

/// The start of glob `glob` every name it matches begins with: up to its
/// first glob character (`*`, `?`, `[`, `{`, or a `\\` escape).
fn literal_prefix(glob: &str) -> &str {
    glob.split_once(['*', '?', '[', '{', '\\'])
        .map_or(glob, |(prefix, _)| prefix)
}

/// The ref lists one read returns: the request's `refKinds` (`"tags"`,
/// `"branches"`), else both. A list the request leaves out is neither read
/// nor shown, so "the newest tags" costs no page of branches. Read from the
/// request's wire row: the field takes effect when the contract publishes it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct RefLists {
    pub(super) tags: bool,
    pub(super) branches: bool,
}

impl RefLists {
    pub(super) fn of(asked: &Value) -> Self {
        let named = asked.get("refKinds").and_then(Value::as_array);
        let Some(kinds) = named.filter(|kinds| !kinds.is_empty()) else {
            return Self {
                tags: true,
                branches: true,
            };
        };
        let names = |kind: &str| kinds.iter().any(|named| named == kind);
        Self {
            tags: names("tags"),
            branches: names("branches"),
        }
    }
}

/// Repository `repo`'s tags, newest version first: the whole tag list
/// (one git-refs listing) is ordered, so every page continues one order.
fn newest_tags(refs: Vec<TagRef>, repo: &str) -> Vec<TagRef> {
    let mut names = refs.iter().map(|tag| tag.name.clone()).collect::<Vec<_>>();
    super::tag_order::newest_first(&mut names, repo);
    let mut by_name = refs
        .into_iter()
        .map(|tag| (tag.name.clone(), tag))
        .collect::<std::collections::HashMap<_, _>>();
    names
        .into_iter()
        .filter_map(|name| by_name.remove(&name))
        .collect()
}

/// Bytes of code per language on the default branch, largest first, with
/// the rename warning a renamed repository's other operations carry.
pub(super) async fn languages(
    provider: &GitHubProvider,
    query: &GhStructureQueryLanguages,
    context: &RequestContext,
) -> Result<ToolData, ProviderError> {
    let languages = provider
        .transport
        .repository_languages(query.owner.as_str(), query.repo.as_str(), context)
        .await?;
    let languages: Map<String, Value> = languages
        .into_iter()
        .map(|(name, bytes)| (name, json!(bytes)))
        .collect();
    // A renamed repository is named as it is now, as every other operation
    // names it.
    let renamed = crate::gh_shared::canonical_query(
        provider,
        query,
        query.owner.as_str(),
        query.repo.as_str(),
        context,
    )
    .await?;
    let named = renamed.as_ref().map_or(query, |(_, canonical)| canonical);
    let mut value = json!({
        "owner": named.owner,
        "repo": named.repo,
        "unit": "bytes",
        "languages": languages,
    });
    // The bytes are the default branch's: name it and the commit it stands
    // at when the endpoints answer, without failing a languages-only mock or
    // call.
    if let Ok(branch) =
        default_branch(provider, query.owner.as_str(), query.repo.as_str(), context).await
    {
        if let Ok(sha) = provider
            .resolve_reference(
                query.owner.as_str(),
                query.repo.as_str(),
                Some(&branch),
                context,
            )
            .await
        {
            value["commitSha"] = Value::from(sha);
        }
        value["defaultBranch"] = Value::from(branch);
    }
    if let Some((warning, _)) = renamed {
        push_warning_front(&mut value, warning);
    }
    octocode_runtime_base::response::result::finish_calls(&mut value);
    Ok(ToolData::from(value))
}

#[cfg(test)]
mod ref_list_tests;

/// A ref as a glob listing states it: `"<name> <commitSha>"`. A git ref name
/// holds no space (git-check-ref-format), so the first space splits it back;
/// the name stays a value, never a JSON key the output secret gate would read
/// as an assignment.
fn named_ref(name: &str, sha: &str) -> String {
    format!("{name} {sha}")
}
