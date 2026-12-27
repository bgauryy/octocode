//! The `lspSearch` row of a dispatch.
use super::*;
use std::future::Future;
use std::task::Poll;

impl DomainDispatcher {
    /// Execute one `lspSearch` row asynchronously on the Tokio reactor without
    /// spawning an OS thread per query or holding an outer CPU guard across
    /// LSP IPC waits. Preserves exact panic containment (`Phase::Row` with
    /// panic site), cancellation, checkout commit, shown paths, and source
    /// masking of [`Self::execute`].
    pub(crate) async fn execute_lsp_row_async(
        &self,
        query: &CheckedQuery,
        context: &ExecutionContext,
    ) -> Result<DomainResult, ExecutionError> {
        context.check()?;
        let started = std::time::SystemTime::now();
        let mut run = std::pin::pin!(self.execute_lsp_async(query, context, false));
        let result = match std::future::poll_fn(|cx| {
            match octocode_engine::contain::catch(Phase::Row, || run.as_mut().poll(cx)) {
                Ok(poll) => poll.map(Ok),
                Err(panic) => Poll::Ready(Err(panic)),
            }
        })
        .await
        {
            Ok(outcome) => outcome?,
            Err(panic) => {
                let at = panic
                    .site
                    .map(|site| format!(" at {site}"))
                    .unwrap_or_default();
                DomainResult::failure(
                    ErrorCode::ExecutionFailed,
                    format!("The tool row panicked{at}; this is a tool defect."),
                    Vec::new(),
                    None,
                )
            }
        };
        Ok(self.finish_row_output(ToolId::LspSearch, query, result, started))
    }

    pub(super) fn execute_lsp(
        &self,
        query: &Value,
        context: &ExecutionContext,
        egress: bool,
    ) -> Result<DomainResult, ExecutionError> {
        self.handle
            .block_on(self.execute_lsp_async(query, context, egress))
    }

    async fn execute_lsp_async(
        &self,
        query: &Value,
        context: &ExecutionContext,
        egress: bool,
    ) -> Result<DomainResult, ExecutionError> {
        // The session uses lspSearch: from now on a row that names a file
        // warms its server (`lsp.prewarm`).
        prewarm::open(&self.lsp_execution_config);
        let query: LspSearchQuery = match dispatch::parse_query(query) {
            Ok(query) => query,
            Err(row) => return Ok(*row),
        };
        let requested = lsp_search_query::path(&query).map(str::to_owned);
        match within_request(
            context,
            self.reply_budget,
            octocode_tool_lsp::lsp_search::execute(
                query,
                context,
                &self.lsp_pool,
                self.local_paths(ToolId::LspSearch, egress),
                &self.lsp_execution_config,
                local_response_window(ToolId::LspSearch, context, self.limits.auto_page_chars),
                &self.lsp_answers,
            ),
        )
        .await?
        {
            Ok(mut data) => {
                octocode_tool_lsp::lsp_search::wire::lean(&mut data, requested.as_deref());
                Ok(dispatch::value_result(data))
            }
            Err(failure) => {
                // A cancelled/expired request is a runtime outcome,
                // not a provider failure.
                context.check()?;
                let missing = failure.code == ErrorCode::NotFound;
                // No tip here: the response stage states the code's tip
                // for lspSearch (`ToolOutput::error_hint`).
                let mut row = DomainResult::provider(
                    failure.code,
                    failure.message,
                    Vec::new(),
                    None,
                    Upstream {
                        retryable: failure.retryable,
                        http_status: None,
                        rate_limit: None,
                    },
                );
                // The same recovery every local tool gives a missing path.
                if missing
                    && let Some(next) = requested.as_deref().and_then(|requested| {
                        octocode_runtime_base::response::result::missing_path_lead(
                            &self.paths,
                            requested,
                        )
                    })
                {
                    octocode_runtime_base::response::result::attach_calls(&mut row.data, next);
                }
                Ok(row)
            }
        }
    }
}
