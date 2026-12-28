//! Calls of a method the anchor overrides. The server defines such a call
//! at the overridden method, yet at run time it runs the override when the
//! object is of the overriding type. It is not listed as a call of the
//! anchor; the row names it and leads to the overridden method's own
//! request.
use super::*;
use octocode_runtime_base::policy::path::PathPolicy;

/// The sites a row names of one overridden method; the related request
/// lists every one.
const NAMED_SITES: usize = 5;

/// One concrete method (`member`) the method at `by` overrides, and the
/// answer's sites that use it.
#[derive(Debug)]
pub(in crate::lsp_search) struct Overridden {
    by: Site,
    member: Site,
    sites: Vec<Site>,
}

impl Overridden {
    /// Of the sites that use `another` method than the one at `anchor`,
    /// those whose method it overrides, by method. A site written
    /// `super.m()` runs the overridden method itself, never the override.
    /// Only cancellation fails.
    pub(in crate::lsp_search) async fn among(
        parts: (&NativeLspClient, &SnippetReadPolicy, &dyn CancellationCheck),
        sources: &mut SourceCache<'_>,
        anchor: &Site,
        another: &[(Site, Place)],
    ) -> Result<Vec<Self>, LspFailure> {
        if another.is_empty() {
            return Ok(Vec::new());
        }
        let mut found = Vec::new();
        for member in implemented_members(parts, sources, anchor).await? {
            let mut sites = Vec::new();
            for (site, target) in another {
                if target.path == member.path
                    && target.line == member.line
                    && !sites.contains(site)
                    && !through_super(sources, site).await
                {
                    sites.push(site.clone());
                }
            }
            if !sites.is_empty() {
                found.push(Self {
                    by: anchor.clone(),
                    member,
                    sites,
                });
            }
        }
        Ok(found)
    }
}

/// Whether the receiver written before `site` is `super`.
async fn through_super(sources: &mut SourceCache<'_>, site: &Site) -> bool {
    let Some(source) = sources.get(&site.path).await else {
        return false;
    };
    let units = source
        .content
        .lines()
        .nth(usize::try_from(site.line).unwrap_or(usize::MAX))
        .unwrap_or_default()
        .encode_utf16()
        .take(usize::try_from(site.character).unwrap_or(usize::MAX))
        .collect::<Vec<_>>();
    let before = String::from_utf16_lossy(&units);
    let receiver = before
        .trim_end()
        .trim_end_matches(['.', ':'])
        .trim_end_matches(['(', ')']);
    receiver
        .strip_suffix("super")
        .is_some_and(|rest| !rest.ends_with(octocode_engine::text::is_ident_char))
}

/// Name on `row` the calls of the methods it overrides, and lead to each
/// method's own request.
pub(in crate::lsp_search) fn disclose_overridden(
    row: &mut Value,
    query: &crate::lsp_search::LspSearchQuery,
    overridden: &[Overridden],
    paths: &PathPolicy,
) {
    let shown = |site: &Site| {
        let path = paths
            .workspace_relative(&site.path)
            .unwrap_or_else(|| site.path.clone());
        format!("{path}:{}", site.line + 1)
    };
    for Overridden { by, member, sites } in overridden {
        let mut named = sites.iter().map(shown).collect::<Vec<_>>();
        named.dedup();
        let (named, remaining) = named.split_at(NAMED_SITES.min(named.len()));
        let more = remaining.len();
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        octocode_runtime_base::response::paging::push_warnings(
            row,
            [format!(
                "Not listed as calls of {}: {}{more}. They call the method it overrides ({}) and run it when the object is of its type; the related call lists them.",
                shown(by),
                named.join(", "),
                shown(member),
            )],
        );
        super::implements::lead_to_member(row, query, member);
    }
}
