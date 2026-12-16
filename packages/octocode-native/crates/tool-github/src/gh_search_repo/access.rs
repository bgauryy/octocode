use octocode_contract_types::{
    GhSearchRepoQuery, GhSearchRepoQuerySearchFilters, KeptRepositories,
};

pub(super) fn owner(q: &GhSearchRepoQuery) -> Option<&str> {
    match q {
        GhSearchRepoQuery::Search(q) => q.owner.as_ref().map(|x| x.as_str()),
        GhSearchRepoQuery::List(q) => Some(&q.owner),
        GhSearchRepoQuery::Get(q) => Some(&q.owner),
    }
}
pub(super) fn repo(q: &GhSearchRepoQuery) -> Option<&str> {
    match q {
        GhSearchRepoQuery::Search(q) => q.repo.as_ref().map(|x| x.as_str()),
        GhSearchRepoQuery::Get(q) => Some(&q.repo),
        GhSearchRepoQuery::List(_) => None,
    }
}
/// The one repository `q` reads and nothing else: a `get`, or a search that
/// only names it, which that repository answers whatever its archive state.
pub(super) fn exact(q: &GhSearchRepoQuery) -> Option<(&str, &str)> {
    let narrowed = match q {
        GhSearchRepoQuery::Search(q) => {
            !q.keywords.is_empty() || !q.match_in.is_empty() || q.filters.is_some()
        }
        GhSearchRepoQuery::List(_) => true,
        GhSearchRepoQuery::Get(_) => false,
    };
    (!narrowed).then(|| owner(q).zip(repo(q)))?
}
/// Where the page starts in GitHub's order (rows the walk's earlier pages
/// passed, an owner listing's archive-filtered rows included); 0 on a first
/// page.
pub(super) fn row_offset(q: &GhSearchRepoQuery) -> usize {
    let offset = match q {
        GhSearchRepoQuery::Search(q) => q.row_offset,
        GhSearchRepoQuery::List(q) => q.row_offset,
        GhSearchRepoQuery::Get(_) => None,
    };
    offset.map_or(0, |offset| {
        octocode_engine::num::saturating_usize(offset.get())
    })
}
/// The caller's `limit`: the rows each page holds at most, a cursor page as
/// the first; without it a page fills the row's share of the response page.
pub(super) fn limit(q: &GhSearchRepoQuery) -> Option<usize> {
    let limit = match q {
        GhSearchRepoQuery::Search(q) => q.limit,
        GhSearchRepoQuery::List(q) => q.limit,
        GhSearchRepoQuery::Get(_) => None,
    };
    limit.map(|limit| octocode_engine::num::saturating_usize(limit.get()))
}
pub(super) fn fields(q: &GhSearchRepoQuery) -> Vec<String> {
    match q {
        GhSearchRepoQuery::Search(q) => q.fields.iter().map(ToString::to_string).collect(),
        GhSearchRepoQuery::List(q) => q.fields.iter().map(ToString::to_string).collect(),
        GhSearchRepoQuery::Get(q) => q.fields.iter().map(ToString::to_string).collect(),
    }
}
pub(super) fn filters(q: &GhSearchRepoQuery) -> Option<&GhSearchRepoQuerySearchFilters> {
    match q {
        GhSearchRepoQuery::Search(q) => q.filters.as_ref(),
        _ => None,
    }
}
pub(super) fn archive(q: &GhSearchRepoQuery) -> KeptRepositories {
    match q {
        GhSearchRepoQuery::Search(q) => q.filters.as_ref().and_then(|f| f.archive),
        GhSearchRepoQuery::List(q) => q.filters.as_ref().and_then(|f| f.archive),
        GhSearchRepoQuery::Get(_) => Some(KeptRepositories::Include),
    }
    .unwrap_or(KeptRepositories::Exclude)
}
/// What a search does with forks: GitHub leaves them out unless asked, and a
/// search of one owner's repositories asks, its rows marking each.
pub(super) fn fork(q: &GhSearchRepoQuery) -> KeptRepositories {
    let asked = match q {
        GhSearchRepoQuery::Search(q) => q.filters.as_ref().and_then(|f| f.fork),
        GhSearchRepoQuery::List(_) | GhSearchRepoQuery::Get(_) => Some(KeptRepositories::Include),
    };
    asked.unwrap_or(if owner(q).is_some() {
        KeptRepositories::Include
    } else {
        KeptRepositories::Exclude
    })
}
pub(super) fn keywords(q: &GhSearchRepoQuery) -> Vec<String> {
    match q {
        GhSearchRepoQuery::Search(q) => q.keywords.iter().map(ToString::to_string).collect(),
        _ => Vec::new(),
    }
}
pub(super) fn order(q: &GhSearchRepoQuery) -> &str {
    match q {
        GhSearchRepoQuery::List(q) => match q.sort.order {
            octocode_contract_types::SortOrder::Asc => "asc",
            octocode_contract_types::SortOrder::Desc => "desc",
        },
        _ => "desc",
    }
}
/// The row field the rows are ordered by, when a default row leaves it to
/// `fields`: a push time or a search's forks (`stars` is on every row; a
/// help-wanted count is on none).
pub(super) fn sorted_detail(q: &GhSearchRepoQuery) -> Option<&'static str> {
    let q = match q {
        GhSearchRepoQuery::List(_) => return Some("pushedAt"),
        GhSearchRepoQuery::Search(q) => q,
        GhSearchRepoQuery::Get(_) => return None,
    };
    match serde_json::to_value(&q.sort).ok()?["by"].as_str()? {
        "forks" => Some("forks"),
        "pushedAt" => Some("pushedAt"),
        _ => None,
    }
}
pub(super) fn search_sort(q: &GhSearchRepoQuery) -> Option<String> {
    let GhSearchRepoQuery::Search(q) = q else {
        return None;
    };
    let value = serde_json::to_value(&q.sort).ok()?;
    let by = match value["by"].as_str()? {
        "relevance" => return None,
        "stars" => "stars",
        "forks" => "forks",
        "helpWantedIssueCount" => "help-wanted-issues",
        // GitHub's `updated` search order is push time (live, 2026-12-12).
        "pushedAt" => "updated",
        _ => return None,
    };
    Some(format!("{by}:{}", value["order"].as_str()?))
}
