use octocode_contract_types::GhGetFileContentQuery;
use octocode_tools_shared::variant_field::variant_field;

/// Binds `$q` to the query struct of every view.
macro_rules! each {
    ($query:expr, $q:ident, $body:expr) => {
        variant_field!($query, each [
            GhGetFileContentQuery::Content0, GhGetFileContentQuery::ContentRanges,
            GhGetFileContentQuery::ContentMatchString, GhGetFileContentQuery::Compact3,
            GhGetFileContentQuery::CompactRanges, GhGetFileContentQuery::CompactMatchString,
            GhGetFileContentQuery::Auto6, GhGetFileContentQuery::AutoRanges, GhGetFileContentQuery::AutoMatchString,
            GhGetFileContentQuery::Symbols,
        ] $q => $body)
    };
}
pub(super) fn owner(q: &GhGetFileContentQuery) -> &str {
    each!(q, v, v.owner.as_str())
}
pub(super) fn repo(q: &GhGetFileContentQuery) -> &str {
    each!(q, v, v.repo.as_str())
}
pub(super) fn path(q: &GhGetFileContentQuery) -> &str {
    each!(q, v, v.path.as_str())
}
pub(super) fn reference(q: &GhGetFileContentQuery) -> Option<&str> {
    each!(q, v, v.ref_.as_ref().map(|r| r.as_str()))
}
pub(super) fn progress(
    q: &GhGetFileContentQuery,
) -> Option<&octocode_contract_types::ReadProgress> {
    each!(q, v, v.read_progress.as_ref())
}
pub(super) fn set_path(
    q: &mut GhGetFileContentQuery,
    path: &str,
) -> Result<(), octocode_github::ProviderError> {
    each!(q, v, {
        v.path = path.parse().map_err(decode_display)?;
        Ok(())
    })
}

pub(super) fn decode_display(error: impl std::fmt::Display) -> octocode_github::ProviderError {
    octocode_github::ProviderError::new(
        octocode_github::ProviderErrorKind::Decode,
        error.to_string(),
    )
}
