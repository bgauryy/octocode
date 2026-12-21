//! One tree listing: the walk, its page and the broadened lead of an empty filtered listing.
use super::*;

pub(super) async fn execute_tree(
    provider: &GitHubProvider,
    query: &GhStructureQueryTree,
    context: &RequestContext,
    home: &Path,
    blobs: Option<&BlobSource>,
    (read_commit, window): (&mut Option<String>, Option<usize>),
) -> Result<ToolData, ProviderError> {
    let scope = Scope::of(query)?;
    let (resolved_branch, commit_sha) = resolve_listing_ref(provider, query, context).await?;
    *read_commit = Some(commit_sha.clone());
    // A listing is read and continued under the canonical name:
    // later requests skip the redirect, and every lead names the
    // repository as it is now.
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
    let listing = Listing {
        owner: &query.owner,
        repo: &query.repo,
        commit_sha: &commit_sha,
        root: &scope.path,
        max_depth: scope.depth,
    };
    // Continuations read the same commit.
    let pinned = GhStructureQueryTree {
        ref_: Some(commit_sha.parse().map_err(
            |error: octocode_contract_types::error::ConversionError| {
                ProviderError::new(ProviderErrorKind::Decode, error.to_string())
            },
        )?),
        ..query.clone()
    };
    let pace = Pace::of(query.walk_offset, context);
    let row_chars = octocode_runtime_base::response::page_windows::row_window(window);
    // A listing in path order lists each entry where its walk finds it, so a
    // huge tree's walk is listed window by window, its first page as soon as
    // it is full; a rank or a materialize needs the whole selection first.
    let streamed = query.materialize != Some(true)
        && sort_key(&query.sort) == (SortKey::Path, octocode_contract_types::SortOrder::Asc);
    let stream = streamed.then_some(Stream {
        scope: &scope,
        window: row_chars,
    });
    let (mut traversal, mut earlier, next_walk) =
        match traverse(provider, &listing, (pace, stream), context).await? {
            Walked::Done(traversal) => (*traversal, Traversal::default(), None),
            Walked::Paused { reads } => {
                let mut value = paused_listing(&pinned, &resolved_branch, &commit_sha, reads);
                if let Some(warning) = renamed_warning {
                    push_warning_front(&mut value, warning);
                }
                return Ok(ToolData::from(value));
            }
            Walked::Window(walked) => {
                let WalkWindow {
                    own,
                    earlier,
                    reads,
                    done,
                } = *walked;
                (own, earlier, (!done).then_some(reads))
            }
        };
    // A folder glob discards the folder itself. Remember whether the walk
    // actually saw it before filtering, without another provider request.
    let child = shallow_child(&scope, &pinned, &traversal);
    let boundary = scope.boundary_folders(&traversal.entries);
    scope.select(&mut traversal);
    // The windows before this one listed what their reads kept.
    scope.filter_entries(&mut earlier);
    // Every page reads the whole tree of the pinned commit, so a rank is
    // over the whole listing before its page is cut.
    let ranked = rank(&mut traversal.entries, &query.sort);
    // The materialize writes the whole selection whatever page is shown:
    // once, before the page is fitted, its facts set beside every fit.
    let mut written = json!({});
    let materialize_resume = if query.materialize == Some(true) {
        materialize_page(
            provider,
            query,
            &scope,
            &commit_sha,
            &traversal.entries,
            &boundary,
            home,
            blobs,
            context,
            &mut written,
        )
        .await?
    } else {
        None
    };
    // A resumed materialize is anchored by `location`: its first call already
    // listed these entries, and its `nextPage` reads the rest of the listing.
    let resumed = query.materialize == Some(true)
        && query.materialize_offset.is_some()
        && written.get("location").is_some();
    let window = row_chars;
    let start = row_offset(query).min(traversal.entries.len());
    let rest = &traversal.entries[start..];
    // At most `limit` rows; without one, as many as the window holds.
    let limit = query.limit.map_or(usize::MAX, |limit| {
        octocode_engine::num::saturating_usize(limit.get())
    });
    let candidates = if resumed {
        0
    } else if next_walk.is_some() {
        // A window the walk goes on past lists all its walk found: the walk
        // stopped once that filled the page.
        rest.len()
    } else {
        fit_candidates(&rest[..rest.len().min(limit)], window)
    };
    // The whole selection's facts: this window's and the windows' before it.
    let listing_facts = std::cell::LazyCell::new(|| ListingFacts::of(&earlier, &traversal));
    // A materialize lists links and reads nothing of them.
    let targets = if query.materialize == Some(true) {
        LinkTargets::new()
    } else {
        link_targets(
            provider,
            (listing.owner, listing.repo),
            &rest[..candidates],
            context,
        )
        .await?
    };
    let page_of = |shown: usize| {
        let page = ListingPage::of(query, &traversal.entries, shown)
            .in_window(earlier.entries.len(), next_walk);
        let value = listed_page(
            &ListedPage {
                query,
                pinned: &pinned,
                scope: &scope,
                traversal: &traversal,
                targets: &targets,
                ranked,
                resolved_branch: &resolved_branch,
                commit_sha: &commit_sha,
                written: &written,
                renamed_warning: renamed_warning.as_deref(),
                materialize_resume,
                facts: (page.states_listing()
                    || (next_walk.is_none() && (traversal.contents_limit || traversal.missed())))
                .then(|| &*listing_facts),
            },
            &page,
        );
        (page, value)
    };
    let (page, value) = if next_walk.is_some() {
        page_of(candidates)
    } else {
        crate::gh_shared::search::fit_rows(candidates, window, page_of, |(_, value)| {
            value.as_ref().map_or(0, |value| {
                octocode_runtime_base::response::read_share::published_row_chars(
                    ToolId::GhStructure,
                    value,
                )
            })
        })
    };
    let mut value = value?;
    if resumed && let Some(map) = value.as_object_mut() {
        map.remove("files");
        map.remove("pagination");
        map.remove("summary");
    }
    if resumed {
        octocode_runtime_base::response::collection::remove_row_walk(&mut value);
    }
    let mut output = ToolData::from(Value::Null);
    if !resumed
        && page.next_walk.is_none()
        && structure_is_empty(&value)
        && value.get("isPartial").is_none()
    {
        // A page past the end is no empty listing: the response stage states
        // it `outOfRange` from its page block, with no broadened lead.
        output.status = Some("empty");
        match broaden_listing(&pinned, child).filter(|_| !page.past_end()) {
            // The globs are only mis-written: the one repaired listing and
            // the hint that names the fix.
            Some(Broadened::Repaired { lead, hint }) => {
                octocode_runtime_base::response::result::attach_related(&mut value, lead);
                octocode_runtime_base::response::result::add_hints(&mut value, [hint]);
            }
            Some(Broadened::Hint(hint)) => {
                octocode_runtime_base::response::result::add_hints(&mut value, [hint]);
            }
            Some(Broadened::Dropped(lead)) => {
                octocode_runtime_base::response::broaden::set_broadened(
                    &mut value,
                    &query_row(&pinned, &[]),
                    lead,
                );
            }
            None => {}
        }
    }
    octocode_runtime_base::response::result::finish_calls(&mut value);
    output.data = value;
    Ok(output)
}

/// What one tree page is built from besides the page itself.
struct ListedPage<'a> {
    query: &'a GhStructureQueryTree,
    pinned: &'a GhStructureQueryTree,
    scope: &'a Scope,
    traversal: &'a Traversal,
    targets: &'a LinkTargets,
    ranked: bool,
    resolved_branch: &'a str,
    commit_sha: &'a str,
    /// What the materialize wrote and states (`location`, its calls and
    /// partial marks), `{}` without one.
    written: &'a Value,
    renamed_warning: Option<&'a str>,
    materialize_resume: Option<MaterializeResume>,
    facts: Option<&'a ListingFacts>,
}

/// The whole selection's facts a page states once: its counts, and what the
/// filters left out, over a streamed walk's earlier windows too.
struct ListingFacts {
    summary: Value,
    excluded: usize,
    test_code_excluded: usize,
}

impl ListingFacts {
    fn of(earlier: &Traversal, own: &Traversal) -> Self {
        Self {
            summary: summary(earlier.entries.iter().chain(&own.entries)),
            excluded: earlier.excluded + own.excluded,
            test_code_excluded: earlier.test_code_excluded + own.test_code_excluded,
        }
    }
}

/// The row of one tree page, as the listing states it: the page's entries
/// named from the listed `path`, the whole listing's facts on its first
/// page, the commit, the page block, the walk's limits and the calls that
/// continue it. Built from what the walk read, with no request, so the page
/// is fitted by building it.
fn listed_page(listed: &ListedPage<'_>, page: &ListingPage<'_>) -> Result<Value, ProviderError> {
    let ListedPage {
        query,
        pinned,
        scope,
        traversal,
        targets,
        ranked,
        ..
    } = *listed;
    let counts = folder_counts(page.entries, traversal);
    let mut value = json!({
        "owner": query.owner,
        "repo": query.repo,
    });
    // The listed directory, stated once; each entry names its own
    // repository path.
    if !scope.path.is_empty() {
        value["path"] = json!(scope.path);
    }
    value["files"] = Value::Array(if ranked {
        ranked_structure(page.entries, targets, &counts)
    } else {
        build_structure(page.entries, targets, &counts)
    });
    // The whole listing's counts are one fact of the pinned commit: its
    // first page states them, and a later page repeats them only when this
    // walk missed entries (its counts are then what this call saw).
    // A streamed walk knows them once it ends: its last window states them.
    let walked_on = page.next_walk.is_some();
    if let Some(facts) = listed.facts {
        value["summary"] = facts.summary.clone();
        if facts.excluded > 0 {
            value["excludedCount"] = json!(facts.excluded);
        }
        if facts.test_code_excluded > 0 {
            value["testCodeExcluded"] = json!({"files": facts.test_code_excluded});
        }
    }
    // `commitSha` is the listed commit on every page; `ref` names the branch
    // or tag that resolved to it, never the commit itself, so a later page
    // (its cursor pins the commit) renames nothing.
    if !listed
        .resolved_branch
        .eq_ignore_ascii_case(listed.commit_sha)
    {
        value["ref"] = json!(listed.resolved_branch);
    }
    value["commitSha"] = json!(listed.commit_sha);
    page.paginate(&mut value);
    if let Some(written) = listed.written.as_object() {
        for (key, fact) in written {
            if key == "warnings" {
                let notes = fact
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned);
                octocode_runtime_base::response::paging::push_warnings(&mut value, notes);
            } else {
                value[key] = fact.clone();
            }
        }
    }
    disclose_limits(traversal, page, &mut value);
    // A huge tree's walk goes on past its first page: say once how to cut it.
    if page.first() && walked_on {
        octocode_runtime_base::response::paging::push_warnings(
            &mut value,
            [
                "GitHub truncated this tree, so it is walked folder by folder: each page lists what the walk finds next; a narrower path lists in fewer calls."
                    .to_owned(),
            ],
        );
    }
    if page.first()
        && let Some(note) = folder_globs_note(query, traversal)
    {
        octocode_runtime_base::response::paging::push_warnings(&mut value, [note]);
    }
    // A rank over a walk that missed entries is a rank of what it listed.
    if ranked && (traversal.contents_limit || traversal.missed()) {
        octocode_runtime_base::response::paging::push_warnings(
            &mut value,
            [
                "sort ranks only the entries this listing read; an unread entry may rank higher."
                    .to_owned(),
            ],
        );
    }
    // A walk that missed entries wrote what it saw: never a complete checkout.
    if (traversal.contents_limit || traversal.missed())
        && let Some(state) = value.pointer_mut("/location/coverage/state")
    {
        *state = json!("partial");
    }
    state_checkout_partial_once(&mut value);
    // A directory GitHub capped is complete only in a checkout: the clone
    // reaches the entries this listing cannot, so the row needs it. A
    // selection one call cannot finish is finished by its own continuation.
    if traversal.contents_limit {
        value["calls"]["cloneRepo"] = octocode_runtime_base::response::result::required_call(
            clone_lead(query, scope, listed.commit_sha),
        );
    }
    if let Some(warning) = listed.renamed_warning {
        push_warning_front(&mut value, warning.to_owned());
    }
    attach_continuations(
        &mut value,
        pinned,
        scope,
        page,
        traversal.missed(),
        listed.materialize_resume,
    )?;
    Ok(value)
}

/// The page of a walk the call's time paused ([`Walked::Paused`]): nothing
/// is listed yet, since a listing orders, counts and pages its whole
/// selection; `next.nextPage` replays the `reads` made so far at the same
/// commit and walks on, so walking every page lists each entry once.
pub(super) fn paused_listing(
    pinned: &GhStructureQueryTree,
    resolved_branch: &str,
    commit_sha: &str,
    reads: usize,
) -> Value {
    let mut value = json!({"owner": pinned.owner, "repo": pinned.repo});
    if !resolved_branch.eq_ignore_ascii_case(commit_sha) {
        value["ref"] = json!(resolved_branch);
    }
    value["commitSha"] = json!(commit_sha);
    octocode_runtime_base::response::paging::mark_partial(
        &mut value,
        octocode_runtime_base::response::paging::PartialReason::WalkDeadline,
        &[format!(
            "Walk paused at its time budget after {reads} folder reads: nothing is listed until next ends the walk; a narrower path lists in fewer calls."
        )],
    );
    if let Some(call) = octocode_runtime_base::response::collection::continued_page(
        ToolId::GhStructure,
        query_row(pinned, &[]),
        "walkOffset",
        reads,
        &[],
    ) {
        octocode_runtime_base::response::collection::insert_row_walk(
            &mut value,
            ToolId::GhStructure,
            call,
        );
    }
    octocode_runtime_base::response::result::finish_calls(&mut value);
    value
}

/// The note of a listing whose `include` globs end in `/` and kept folders
/// alone: such a glob matches a folder, not what it holds, so the listing
/// names the folders and no file below them; the same glob with `**` lists
/// their entries. `None` when a file was kept or no glob ends in `/`.
fn folder_globs_note(query: &GhStructureQueryTree, traversal: &Traversal) -> Option<String> {
    let folders = query
        .include
        .iter()
        .map(|glob| glob.as_str())
        .filter(|glob| glob.ends_with('/') && !glob.starts_with('!'))
        .collect::<Vec<_>>();
    let only_folders = !traversal.entries.is_empty()
        && traversal
            .entries
            .iter()
            .all(|entry| entry.kind == EntryKind::Dir);
    if folders.is_empty() || !only_folders {
        return None;
    }
    if query.max_depth.is_some_and(|depth| depth.get() == 1) {
        return Some("A trailing / selects folders. At maxDepth 1, list a returned folder as path to see its children. Rebase any filters first.".to_owned());
    }
    // A glob with no other `/` names a folder at any depth: `**/` keeps that.
    let deep = folders
        .iter()
        .map(|glob| {
            if glob.trim_end_matches('/').contains('/') {
                format!("{glob}**")
            } else {
                format!("**/{glob}**")
            }
        })
        .collect::<Vec<_>>();
    let folders = folders
        .iter()
        .map(|glob| (*glob).to_owned())
        .collect::<Vec<_>>();
    Some(format!(
        "include {} matches folders, not what they hold; {} lists their entries.",
        quoted(&folders),
        quoted(&deep)
    ))
}

/// A single literal folder followed by /** cannot show its children at
/// depth one. Keep exclusions relative to their original root. A file,
/// link or unseen folder never supplies a new path.
fn shallow_child(
    scope: &Scope,
    query: &GhStructureQueryTree,
    walk: &Traversal,
) -> Option<ShallowChild> {
    let [glob] = query.include.as_slice() else {
        return None;
    };
    if scope.depth != 1 || walk.contents_limit || walk.missed() {
        return None;
    }
    let pattern = glob.as_str().strip_prefix('/').unwrap_or(glob.as_str());
    let name = scope.below(pattern).strip_suffix("/**")?;
    if name.is_empty()
        || name.starts_with(['!', '#'])
        || name.contains(['*', '?', '[', '{', '/', '\\'])
    {
        return None;
    }
    let folder = walk
        .entries
        .iter()
        .find(|entry| entry.kind == EntryKind::Dir && scope.below(&entry.path) == name);
    Some(match folder {
        Some(entry)
            if scope.exclude.is_none()
                && scope.path_regex.is_empty()
                && scope.on_kept_side(&entry.path, true) =>
        {
            ShallowChild::Verified(entry.path.clone())
        }
        _ => ShallowChild::Unverified,
    })
}

enum ShallowChild {
    Verified(String),
    Unverified,
}

/// How an empty filtered listing recovers ([`broaden_listing`]).
enum Broadened {
    /// The same listing with its globs repaired, alone: they restate `path`
    /// ([`under_path`]), or name a bare word that matches only an exact name
    /// ([`as_substrings`]). `hint` names the fix.
    Repaired { lead: Value, hint: String },
    /// The same commit's listing without its `include` globs, so what the
    /// tree holds names why they matched nothing.
    Dropped(Value),
    /// Re-rooting might change which entries are allowed.
    Hint(String),
}

/// An empty filtered listing's recovery, never a materialization: when a
/// glob is written from the repository root though `path` is set, the same
/// globs asked relative to it; else, when an entry is a bare word, the same
/// globs with each such word as a substring; else the listing without its
/// `include` globs ([`octocode_runtime_base::response::broaden::broaden`]).
fn broaden_listing(
    pinned: &GhStructureQueryTree,
    child: Option<ShallowChild>,
) -> Option<Broadened> {
    if let Some(child) = child {
        let ShallowChild::Verified(path) = child else {
            return Some(Broadened::Hint(
                "maxDepth 1 cannot reach children. Check the folder and filters at this path before increasing depth.".to_owned(),
            ));
        };
        let mut row = query_row(
            pinned,
            &[
                "include",
                "materialize",
                "rowOffset",
                "walkOffset",
                "materializeOffset",
            ],
        );
        row["path"] = json!(path);
        let input = json!({"queries":[row]});
        octocode_runtime_base::contracts::validate(ToolId::GhStructure.as_str(), input.clone())
            .ok()?;
        return Some(Broadened::Repaired {
            lead: octocode_runtime_base::response::result::Continuation::related_input(ToolId::GhStructure, input).build(),
            hint: "maxDepth 1 lists the folder only. The related query lists its immediate children at the same commit.".to_owned(),
        });
    }
    let mut lead = octocode_runtime_base::response::broaden::broaden(
        ToolId::GhStructure,
        &query_row(pinned, &[]),
        &octocode_runtime_base::response::broaden::Broaden {
            strip: &["materialize"],
            groups: &[&["include"], &["pathRegex"]],
            split_lone_keyword: false,
            loosen_phrase: false,
        },
        1,
    )?;
    let repair = under_path(pinned)
        .map(|(root, rebased)| {
            let hint = if rebased.restated.len() == 1 {
                format!(
                    "include globs are relative to path `{root}`: {} restates it, so it matches nothing below it.",
                    quoted(&rebased.restated)
                )
            } else {
                format!(
                    "include globs are relative to path `{root}`: {} restate it, so they match nothing below it.",
                    quoted(&rebased.restated)
                )
            };
            (rebased.globs, hint)
        })
        .or_else(|| {
            as_substrings(pinned).map(|(bare, globs)| {
                let wrapped = bare
                    .iter()
                    .map(|word| format!("*{word}*"))
                    .collect::<Vec<_>>();
                let hint = if bare.len() == 1 {
                    format!(
                        "include {} matches only that exact name; {} matches a substring.",
                        quoted(&bare),
                        quoted(&wrapped)
                    )
                } else {
                    format!(
                        "include {} match only those exact names; {} match substrings.",
                        quoted(&bare),
                        quoted(&wrapped)
                    )
                };
                (globs, hint)
            })
        });
    let Some((globs, hint)) = repair else {
        return Some(Broadened::Dropped(lead));
    };
    let queries = lead
        .pointer_mut("/input/queries")
        .and_then(Value::as_array_mut)?;
    let mut repaired = queries.first()?.clone();
    repaired["include"] = globs.into();
    // A repaired glob the contract refuses (one grown past its length)
    // falls back to dropping the globs.
    if octocode_runtime_base::contracts::validate(
        ToolId::GhStructure.as_str(),
        json!({ "queries": [&repaired] }),
    )
    .is_err()
    {
        return Some(Broadened::Dropped(lead));
    }
    *queries = vec![repaired];
    Some(Broadened::Repaired { lead, hint })
}

/// `"a"`, `"b"`: the globs a hint names, as written.
fn quoted(globs: &[String]) -> String {
    globs
        .iter()
        .map(|glob| format!("{glob:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The `include` entries that are bare words (no glob character, no `/`,
/// no negation), and the globs with each such word as a substring
/// (`index` → `*index*`): a bare word matches only an entry of exactly that
/// name. `None` when no entry is one.
fn as_substrings(pinned: &GhStructureQueryTree) -> Option<(Vec<String>, Vec<String>)> {
    let bare_word = |glob: &str| {
        !glob.is_empty()
            && !glob.starts_with(['!', '#'])
            && !glob.contains(['*', '?', '[', '{', '/'])
    };
    let bare = pinned
        .include
        .iter()
        .map(|glob| glob.as_str().to_owned())
        .filter(|glob| bare_word(glob))
        .collect::<Vec<_>>();
    if bare.is_empty() {
        return None;
    }
    let globs = pinned
        .include
        .iter()
        .map(|glob| {
            let glob = glob.as_str();
            if bare_word(glob) {
                format!("*{glob}*")
            } else {
                glob.to_owned()
            }
        })
        .collect();
    Some((bare, globs))
}

/// `include` globs asked relative to the listed path ([`under_path`]).
struct Rebased {
    /// Every glob, those that restated `path` without that prefix.
    globs: Vec<String>,
    /// The globs as written that restated `path`.
    restated: Vec<String>,
}

/// The listed `path` and the `include` globs asked relative to it, when a
/// glob restates `path`: globs read paths below the listed directory, as on
/// the local tools, so a glob that starts with `path` itself matches nothing
/// there. Such a glob loses that prefix (and one leading `/`); the others
/// stay as written.
fn under_path(pinned: &GhStructureQueryTree) -> Option<(String, Rebased)> {
    let root = pinned
        .path
        .as_deref()
        .and_then(|path| crate::gh_shared::listing_path(path).ok())
        .filter(|root| !root.is_empty())?;
    let prefix = format!("{root}/");
    // `None` when the glob stands as written.
    let rebased = |glob: &str| {
        let bare = glob.strip_prefix('/').unwrap_or(glob);
        bare.strip_prefix(&prefix)
            .filter(|rest| !rest.is_empty())
            .map(str::to_owned)
    };
    if !pinned
        .include
        .iter()
        .any(|glob| rebased(glob.as_str()).is_some())
    {
        return None;
    }
    let globs = pinned
        .include
        .iter()
        .map(|glob| rebased(glob.as_str()).unwrap_or_else(|| glob.as_str().to_owned()))
        .collect();
    let restated = pinned
        .include
        .iter()
        .map(|glob| glob.as_str().to_owned())
        .filter(|glob| rebased(glob.as_str()).is_some())
        .collect();
    Some((root, Rebased { globs, restated }))
}
