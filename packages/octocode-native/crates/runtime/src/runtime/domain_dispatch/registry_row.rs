//! The rows that ask a public package registry or advisory database,
//! `artifactSearch` and `securityCheck`: a failed one is one row with its
//! provider calls, offering the same `next.retry` every GitHub failure does.
use super::*;
use octocode_tool_packages::artifact::ArtifactError;

impl DomainDispatcher {
    pub(super) fn execute_artifact(
        &self,
        query: &Value,
        context: &ExecutionContext,
        share: Option<&octocode_tool_packages::CallShare>,
    ) -> Result<DomainResult, ExecutionError> {
        let row_query = query;
        let query = match dispatch::parse_query(query) {
            Ok(query) => query,
            Err(row) => return Ok(*row),
        };
        if row_query["preview"] == true {
            let answer = octocode_tool_packages::artifact_search::preview_destinations(
                &query,
                &self.config.resolved.github.api_url,
            );
            return Ok(registry_row(
                ToolId::ArtifactSearch,
                row_query,
                answer.map(
                    |destinations| serde_json::json!({"preview":{"destinations":destinations}}),
                ),
            ));
        }
        // Release tags are checked through the GitHub transport; when its
        // services cannot be built (a malformed API URL), every check says so
        // on its row instead of being skipped.
        let tags: Box<dyn octocode_tool_packages::artifact::ReleaseTags + '_> = match self
            .github_services()
        {
            Ok(services) => Box::new(services.release_tags(context, &self.github_access)),
            Err(error) => Box::new(octocode_tool_packages::artifact::FailedTags(
                octocode_tool_packages::artifact::CheckFailure::Services(error.message.to_string()),
            )),
        };
        let env = self.config.credential_env();
        let call = octocode_tool_packages::artifact_search::ArtifactCall {
            deadline: registry_call_deadline(context, self.reply_budget),
            cancellation: context.cancellation.clone(),
            allow_private_registry: self.config.resolved.network.allow_private_registry,
            timeout: self.limits.network_timeout,
            max_retries: self.limits.max_retries,
            answers: self
                .provider_answers
                .as_deref()
                .map(|answers| answers as &dyn octocode_github::SavedAnswers),
            tags: Some(&*tags),
            env: &env,
            share,
            stats: Some(self.provider_stats.packages.clone()),
        };
        self.handle.block_on(async {
            Ok(registry_row(
                ToolId::ArtifactSearch,
                row_query,
                octocode_tool_packages::artifact_search::execute(query, call).await,
            ))
        })
    }

    pub(super) fn execute_security_check(
        &self,
        query: &Value,
        context: &ExecutionContext,
        share: Option<&octocode_tool_packages::CallShare>,
    ) -> Result<DomainResult, ExecutionError> {
        let row_query = query;
        let query = match dispatch::parse_query(query) {
            Ok(query) => query,
            Err(row) => return Ok(*row),
        };
        if row_query["preview"] == true {
            let answer = octocode_tool_packages::security_check::preview(
                &query,
                &self.config.resolved.github.api_url,
                self.limits.osv_api,
                self.limits.deps_dev_api,
            );
            return Ok(registry_row(ToolId::SecurityCheck, row_query, answer));
        }
        // The repository operation reads GitHub with the row's own credential; when its
        // services cannot be built, the row says so instead of reading nothing.
        let reader: Box<dyn octocode_tool_packages::security_check::RepositoryRead + '_> =
            match self.github_services() {
                Ok(services) => Box::new(services.repository_reader(context, &self.github_access)),
                Err(error) => Box::new(octocode_tool_packages::security_check::FailedRepository(
                    format!(
                        "GitHub could not be read: its transport could not be built ({}).",
                        error.message
                    ),
                )),
            };
        let call = octocode_tool_packages::security_check::SecurityCall {
            deadline: registry_call_deadline(context, self.reply_budget),
            cancellation: context.cancellation.clone(),
            timeout: self.limits.network_timeout,
            max_retries: self.limits.max_retries,
            answers: self
                .provider_answers
                .as_deref()
                .map(|answers| answers as &dyn octocode_github::SavedAnswers),
            config: &self.config.resolved,
            github: Some(&*reader),
            osv_api: self.limits.osv_api,
            deps_dev_api: self.limits.deps_dev_api,
            share,
            stats: Some(self.provider_stats.packages.clone()),
        };
        self.handle.block_on(async {
            Ok(registry_row(
                ToolId::SecurityCheck,
                row_query,
                octocode_tool_packages::security_check::execute(query, call).await,
            ))
        })
    }
}

fn registry_row(tool: ToolId, query: &Value, answer: Result<Value, ArtifactError>) -> DomainResult {
    match answer {
        // A row a retry may complete (securityCheck's partial row when OSV did
        // not answer) offers the same row again, as a failed one does.
        Ok(data) => {
            let mut row = dispatch::data_result(data);
            dispatch::offer_retry(tool, query, &mut row.data);
            row
        }
        Err(error) => {
            let calls = error.calls;
            let mut row = dispatch::provider_failure(
                tool,
                error.message,
                error.code,
                error.hints,
                error.status,
                error.retryable,
            );
            if let Some(seconds) = error.retry_after_seconds {
                row.data["rateLimit"] = serde_json::json!({"retryAfterSeconds": seconds});
            }
            if let Some(calls) = calls {
                octocode_runtime_base::response::result::attach_calls(&mut row.data, *calls);
            }
            dispatch::offer_retry(tool, query, &mut row.data);
            row
        }
    }
}

fn registry_call_deadline(
    context: &ExecutionContext,
    reply_budget: Option<std::time::Duration>,
) -> std::time::Instant {
    context
        .deadline
        .or_else(|| reply_budget.and_then(|budget| std::time::Instant::now().checked_add(budget)))
        .unwrap_or_else(|| octocode_runtime_base::execution::cancel::deadline_of(context))
}

#[cfg(test)]
mod tests;
