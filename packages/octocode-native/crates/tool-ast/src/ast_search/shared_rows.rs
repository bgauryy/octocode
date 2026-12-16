//! Identical `symbols` rows asked at once, such as the rows of one batch,
//! share one walk, outline and page
//! ([`octocode_tools_shared::page_memo::Shared`]). The first row leads; each
//! row that asked for the same page while it was built takes the page it
//! built while what proves it holds
//! ([`super::symbols::execute_symbols_proven`]: the root, every listed file,
//! every admitted directory with its ignore files, the ignore rules outside
//! the walk and the repository markers, unchanged since before the leader's
//! walk). A row whose check fails, or that waited past its own stop,
//! computes its page itself. Nothing is kept once the leader is done.
use super::placed_rows::drop_placing_positions;
use octocode_contract_types::StructureSearchQuerySymbols;
use octocode_runtime_base::response::result::ToolError;
use octocode_tools_shared::page_memo::Shared;
use serde_json::{Value, json};

/// The pages being built now, by [`key`].
static ROWS: Shared<SharedRow> = Shared::new();

/// What a leading row hands the identical rows that waited on it.
struct SharedRow {
    /// Its page as built, before its placing positions are dropped.
    page: Value,
    proof: octocode_engine::stamp::Proof,
}

/// Every input of a page: the query, the path policy and the row's share
/// of the response window.
fn key(
    q: &StructureSearchQuerySymbols,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    response_window: Option<usize>,
) -> String {
    octocode_runtime_base::digest::json_sha256(&json!([
        "symbols",
        paths.identity(),
        q,
        response_window,
    ]))
}

/// One `symbols` page: shared with the identical rows asked at once (see
/// the module).
pub(super) fn symbols_page(
    q: &StructureSearchQuerySymbols,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    response_window: Option<usize>,
) -> Result<Value, ToolError> {
    let placed = |mut page: Value| {
        drop_placing_positions(&mut page);
        page
    };
    let stop = || cancel.check().is_err();
    let key = key(q, paths, response_window);
    #[cfg(test)]
    let hooked = key.clone();
    ROWS.share(
        key,
        &stop,
        |waited| {
            #[cfg(test)]
            tests::on_lead(super::symbols::walk_path(q), &|| ROWS.waiting(&hooked));
            // A row no other row waits on proves nothing and copies nothing.
            match super::symbols::execute_symbols_proven(q, paths, cancel, response_window, waited)
            {
                Ok((page, proof)) => {
                    let handed = proof.filter(|_| waited()).map(|proof| SharedRow {
                        page: page.clone(),
                        proof,
                    });
                    (Ok(placed(page)), handed)
                }
                Err(error) => (Err(error), None),
            }
        },
        |row| row.proof.holds().then(|| Ok(placed(row.page.clone()))),
    )
}

#[cfg(test)]
mod tests;
