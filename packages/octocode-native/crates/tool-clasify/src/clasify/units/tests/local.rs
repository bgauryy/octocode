//! A reader of one local text, judged by a mocked provider: what a row over
//! a local file plans, sends and says of both.
use super::retry::Judging;
use super::*;
use crate::judgment::Evaluator;
use crate::selection::transient_fake::Transient;
use octocode_runtime_base::config::{ConfigOutput, RuntimeSurface};
use octocode_runtime_base::execution::availability::ToolAvailability;
use octocode_runtime_base::execution::{ExecutionError, RuntimeLimits};
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::security::{CheckedQuery, ContentSecurity, Sanitized};
use std::path::{Path, PathBuf};

/// Every local path holds `text`; every other service is the judge's.
pub(in crate::clasify) struct LocalText {
    judging: Judging,
    text: String,
    paths: PathPolicy,
    availability: ToolAvailability,
}

impl LocalText {
    /// A file of `lines` lines, judged by `provider`.
    pub(in crate::clasify) fn new(provider: &Transient, lines: usize) -> Self {
        let judging = Judging {
            evaluator: provider.evaluator(1),
            handle: provider.executor.handle().clone(),
        };
        let availability = ToolAvailability::resolve(judging.config(), RuntimeSurface::Cli);
        Self {
            judging,
            text: (1..=lines)
                .map(|line| format!("Entry {line}: the nightly job copied {line} records.\n"))
                .collect(),
            paths: PathPolicy::new(Default::default()).expect("policy"),
            availability,
        }
    }
}

impl SourceReader for LocalText {
    fn paths(&self) -> &PathPolicy {
        &self.paths
    }
    fn read_paths(&self) -> &PathPolicy {
        &self.paths
    }
    fn security(&self) -> &ContentSecurity {
        self.judging.security()
    }
    fn config(&self) -> &ConfigOutput {
        self.judging.config()
    }
    fn limits(&self) -> &RuntimeLimits {
        self.judging.limits()
    }
    fn home(&self) -> &Path {
        self.judging.home()
    }
    fn handle(&self) -> &tokio::runtime::Handle {
        self.judging.handle()
    }
    fn availability(&self) -> &ToolAvailability {
        &self.availability
    }
    fn evaluator(&self) -> &Evaluator {
        self.judging.evaluator()
    }
    fn output(
        &self,
        tool: ToolId,
    ) -> &'static dyn octocode_runtime_base::response::output::ToolOutput {
        self.judging.output(tool)
    }
    fn execute(
        &self,
        tool: ToolId,
        query: &CheckedQuery,
        context: &ExecutionContext,
    ) -> Result<(Sanitized, Option<String>), ExecutionError> {
        self.judging.execute(tool, query, context)
    }
    fn artifact_preview_destinations(
        &self,
        query: &octocode_contract_types::ArtifactSearchQuery,
    ) -> Result<Vec<Value>, ClassificationError> {
        self.judging.artifact_preview_destinations(query)
    }
    fn retained_github_identity(
        &self,
        context: &ExecutionContext,
    ) -> Result<Option<String>, ClassificationError> {
        self.judging.retained_github_identity(context)
    }
    fn validate_retained_github_identity(
        &self,
        expected: Option<&str>,
        context: &ExecutionContext,
    ) -> Result<(), ClassificationError> {
        self.judging
            .validate_retained_github_identity(expected, context)
    }
    fn text_capture_limit(&self) -> usize {
        usize::MAX
    }
    fn capture_local_text(
        &self,
        query: &Value,
        _: &ExecutionContext,
    ) -> Result<(String, PathBuf, String), ClassificationError> {
        Ok((
            self.text.clone(),
            PathBuf::from(query["path"].as_str().expect("a path")),
            "a".repeat(64),
        ))
    }
    fn capture_github_content(
        &self,
        query: &Value,
        context: &ExecutionContext,
        max_bytes: usize,
    ) -> Result<octocode_github::ContentResponse, ClassificationError> {
        self.judging
            .capture_github_content(query, context, max_bytes)
    }
}
