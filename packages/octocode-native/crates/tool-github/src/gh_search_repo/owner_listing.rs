//! An owner-only repository listing, by latest push.
use super::walk::{Candidate, Enough};
use octocode_github::{GitHubProvider, ProviderError, RepositorySearchItem, RequestContext};

/// What one listing page read from its row offset: the kept repositories
/// in listing order, each with its place in the provider's order, and
/// whether the listing reads on past them.
#[derive(Default)]
pub struct OwnerListing {
    pub(super) kept: Vec<Candidate>,
    /// Rows the archive filter left out of the rows read: archived ones
    /// under `exclude`, non-archived ones under `only`, each at its place.
    pub(super) filtered: Vec<usize>,
    /// The provider's row just past the last one read.
    pub(super) read_to: usize,
    /// The provider supplied a next page or cursor.
    pub(super) more: bool,
}

/// List an owner's repositories by latest push, from provider row `offset`
/// (archive-filtered rows included), `per` rows a provider page. The listing
/// API cannot rank by relevance, and its own default order is creation
/// (oldest first). Search excludes archived repositories by default
/// (`archived:false`); the listing API cannot, so unless `archive` includes
/// them it filters them and keeps reading provider pages until `enough` says
/// the kept rows fill the page or the listing ends (no Link next): the
/// request's own cancellation and the transport's pacing bound the reads,
/// not a page count. A read that goes on past full pages asks for pages that
/// double in size up to GitHub's largest, so rows the filter leaves out cost
/// a few requests however small `per` is. A short page with more behind it
/// keeps the size: a row's place follows from full pages alone, and a larger
/// page that starts elsewhere would repeat rows.
pub async fn owner_listing(
    provider: &GitHubProvider,
    (owner, order): (&str, &str),
    archive: octocode_contract_types::KeptRepositories,
    (offset, per): (usize, usize),
    context: &RequestContext,
    enough: &mut (dyn Enough + Send),
) -> Result<OwnerListing, ProviderError> {
    let mut per = per.max(1);
    let mut listing = OwnerListing::default();
    let mut provider_page = offset / per + 1;
    let mut skip = offset % per;
    loop {
        let (batch, has_next) = provider
            .transport
            .list_owner_repositories(owner, "pushed", order, provider_page, per, context)
            .await?;
        let first = (provider_page - 1) * per;
        let read = batch.len();
        listing.append(batch, first, skip, archive, has_next)?;
        skip = 0;
        if !has_next || enough.holds(&listing.kept) {
            return Ok(listing);
        }
        (provider_page, per) = if read == per {
            page_after(provider_page, per)
        } else {
            (provider_page + 1, per)
        };
    }
}

/// The provider page (its number and size) that reads on past the full page
/// `page` of `per` rows: twice the size where a page of that size starts there and
/// GitHub serves it, else the next page of the same size.
fn page_after(page: usize, per: usize) -> (usize, usize) {
    let doubled = per * 2;
    if page.is_multiple_of(2) && doubled <= octocode_github::MAX_PER_PAGE {
        (page / 2 + 1, doubled)
    } else {
        (page + 1, per)
    }
}

/// Whether the archive filter keeps `item`.
pub(super) fn kept(
    archive: octocode_contract_types::KeptRepositories,
    item: &RepositorySearchItem,
) -> Option<bool> {
    match archive {
        octocode_contract_types::KeptRepositories::Include => Some(true),
        octocode_contract_types::KeptRepositories::Only => item.archived,
        octocode_contract_types::KeptRepositories::Exclude => item.archived.map(|flag| !flag),
    }
}

impl OwnerListing {
    /// The two APIs walk unfiltered rows so archive disclosures and
    /// continuation offsets count the same things.
    pub(super) fn append(
        &mut self,
        batch: Vec<RepositorySearchItem>,
        first: usize,
        skip: usize,
        archive: octocode_contract_types::KeptRepositories,
        has_next: bool,
    ) -> Result<(), ProviderError> {
        let read = batch.len();
        for (at, item) in batch.into_iter().enumerate().skip(skip) {
            let place = first + at;
            let keep = kept(archive, &item).ok_or_else(|| {
                ProviderError::new(
                    octocode_github::ProviderErrorKind::Decode,
                    "GitHub omitted archived status. Set filters.archive to include to list without filtering.",
                )
            })?;
            if keep {
                self.kept.push(Candidate { place, item });
            } else {
                self.filtered.push(place);
            }
        }
        self.read_to = first + read;
        self.more = has_next;
        Ok(())
    }
}
