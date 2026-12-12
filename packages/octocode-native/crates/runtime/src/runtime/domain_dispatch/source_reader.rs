use super::super::github;
use super::DomainDispatcher;
use crate::runtime::tool_output::ToolOutputOf;
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::execution::{ExecutionContext, ExecutionError};
use octocode_runtime_base::{
    config::ConfigOutput,
    id::ToolId,
    policy::path::PathPolicy,
    response::outcome::DomainResult,
    security::{CheckedQuery, ContentSecurity, Sanitized},
};
use octocode_tool_clasify::source_capture::{SourceReader, withheld_github_source};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn retained_access_error() -> octocode_tool_clasify::judgment::ClassificationError {
    octocode_tool_clasify::judgment::ClassificationError::new(
        ErrorCode::ClassificationContextUnavailable,
        "The saved source access identity changed or could not be verified. No saved evidence was returned.",
        "Check source access, then start a fresh request explicitly.",
    )
}

impl SourceReader for DomainDispatcher {
    // What a source reader captures goes to a provider.
    fn paths(&self) -> &PathPolicy {
        self.egress_paths.as_ref()
    }

    fn read_paths(&self) -> &PathPolicy {
        self.paths.as_ref()
    }

    fn security(&self) -> &ContentSecurity {
        &self.security
    }

    fn config(&self) -> &ConfigOutput {
        &self.config
    }

    fn limits(&self) -> &octocode_runtime_base::execution::RuntimeLimits {
        &self.limits
    }

    fn home(&self) -> &Path {
        &self.home
    }

    fn handle(&self) -> &tokio::runtime::Handle {
        &self.handle
    }

    fn availability(&self) -> &octocode_runtime_base::execution::availability::ToolAvailability {
        &self.availability
    }

    fn evaluator(&self) -> &octocode_tool_clasify::judgment::Evaluator {
        &self.evaluator
    }

    fn output(
        &self,
        tool: ToolId,
    ) -> &'static dyn octocode_runtime_base::response::output::ToolOutput {
        tool.output()
    }

    fn execute(
        &self,
        tool: ToolId,
        query: &CheckedQuery,
        context: &ExecutionContext,
    ) -> Result<(Sanitized, Option<String>), ExecutionError> {
        let mut result = self.execute_row_under(tool, query, context, true, None)?;
        // What a source reader captures goes to a provider: a row served as
        // written (structureSearch code shape, lspSearch) shows what the
        // whole-source judgment of each file it cites hides, as a read of
        // that file does, and the gate then judges it.
        let sources = if result.judged.is_written() {
            judged_sources(query, &result.data, self.read_paths(), &self.security)
        } else {
            Vec::new()
        };
        let judged = result.judged.for_egress(&mut result.data, &sources);
        let row = octocode_runtime_base::response::rows::result_row(0, result.data, result.status);
        let response = octocode_runtime_base::response::rows::seal(
            tool,
            vec![row],
            &judged.under("/results/0/data"),
            &octocode_runtime_base::security::Admitted::of([query]),
            &self.security,
            octocode_runtime_base::security::Pii {
                emails: self.config.resolved.output.redact_emails && tool.is_github(),
                uuids: self.config.resolved.output.redact_uuid,
            },
            || context.check(),
        )?;
        Ok((response, result.source_digest))
    }

    fn artifact_preview_destinations(
        &self,
        query: &octocode_contract_types::ArtifactSearchQuery,
    ) -> Result<Vec<Value>, octocode_tool_clasify::judgment::ClassificationError> {
        octocode_tool_packages::artifact_search::preview_destinations(
            query,
            &self.config.resolved.github.api_url,
        )
        .map_err(|error| {
            octocode_tool_clasify::judgment::ClassificationError::new(
                error.code,
                error.message,
                "Correct the registry selection.",
            )
        })
    }

    fn retained_github_identity(
        &self,
        context: &ExecutionContext,
    ) -> Result<Option<String>, octocode_tool_clasify::judgment::ClassificationError> {
        let observed = self
            .github_access
            .identity()
            .map_err(|()| retained_access_error())?;
        self.validate_retained_github_identity(observed.as_deref(), context)?;
        Ok(observed)
    }

    fn validate_retained_github_identity(
        &self,
        expected: Option<&str>,
        context: &ExecutionContext,
    ) -> Result<(), octocode_tool_clasify::judgment::ClassificationError> {
        let check = || {
            context.check().map_err(|error| {
                octocode_tool_clasify::judgment::ClassificationError::new(
                    error.code(),
                    error.to_string(),
                    "Retry the request explicitly.",
                )
            })
        };
        check()?;
        let Some(expected) = expected else {
            return Ok(());
        };
        let identity = self.github_response_identity(context);
        check()?;
        if identity.as_ref().is_ok_and(|identity| identity == expected) {
            Ok(())
        } else {
            Err(retained_access_error())
        }
    }

    fn text_capture_limit(&self) -> usize {
        octocode_engine::num::saturating_usize(octocode_tool_local::local_fetch::MAX_SOURCE_BYTES)
    }

    fn capture_local_text(
        &self,
        query: &Value,
        context: &ExecutionContext,
    ) -> Result<(String, PathBuf, String), octocode_tool_clasify::judgment::ClassificationError>
    {
        let parsed = serde_json::from_value(query.clone()).map_err(|_| {
            octocode_tool_clasify::judgment::ClassificationError::new(
                ErrorCode::InvalidClassificationContext,
                "The local resource query could not be decoded.",
                "Inspect the localFetch schema.",
            )
        })?;
        let captured = octocode_tool_local::local_fetch::capture_text(
            &parsed,
            self.egress_paths.as_ref(),
            context,
        );
        context.check().map_err(|error| {
            octocode_tool_clasify::judgment::ClassificationError::new(
                error.code(),
                error.to_string(),
                "Retry the request explicitly.",
            )
        })?;
        let captured = captured.map_err(local_capture_failure)?;
        Ok((captured.text, captured.canonical, captured.snapshot))
    }

    /// Acquire source bytes through the same GitHub credential, commit
    /// resolution and request budget as a file read.
    fn capture_github_content(
        &self,
        query: &Value,
        context: &ExecutionContext,
        max_bytes: usize,
    ) -> Result<
        octocode_github::ContentResponse,
        octocode_tool_clasify::judgment::ClassificationError,
    > {
        if let Some(withheld) = withheld_github_source(query, &self.paths) {
            return Err(withheld);
        }
        let acquired = self
            .github_services()
            .map_err(Clone::clone)
            .and_then(|services| {
                services.capture_content(
                    query,
                    context,
                    &self.handle,
                    max_bytes,
                    &self.github_access,
                    // The bytes of a symlink are its target's: a target the
                    // egress withholds is never asked for.
                    &|target| {
                        withheld_github_source(&serde_json::json!({"path": target}), &self.paths)
                            .is_some()
                    },
                )
            });
        let read = acquired.map_err(|error| {
            let row = github::provider_error(error);
            octocode_tool_clasify::judgment::ClassificationError {
                failure: row.failure,
                ..octocode_tool_clasify::judgment::ClassificationError::with_hints(
                    row.data["errorCode"]
                        .as_str()
                        .and_then(octocode_runtime_base::id::error_codes::parse)
                        .unwrap_or(ErrorCode::ClassificationContextFailed),
                    row.data["error"]
                        .as_str()
                        .unwrap_or("The GitHub source could not be acquired."),
                    row.data["hints"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                )
            }
        })?;
        match read {
            Ok((read, _)) => Ok(read),
            // A withheld target is refused by its own name, as a capture of
            // that path is.
            Err(target) => Err(
                withheld_github_source(&serde_json::json!({"path": &target}), &self.paths)
                    .unwrap_or_else(|| {
                        octocode_tool_clasify::judgment::ClassificationError::new(
                            ErrorCode::PathPolicyDenied,
                            format!(
                                "The symlink resolves to '{target}', which the security path policy withholds from classification: nothing was fetched or sent to the provider."
                            ),
                            "Classify another file.",
                        )
                    }),
            ),
        }
    }
}

/// The error row of a GitHub read whose text would reach a provider and whose
/// name the egress withholds; its route follows the user's policy `reads`.
/// A refusal with no route carries no `next`.
pub(super) fn withheld_github_read(query: &Value, reads: &PathPolicy) -> Option<DomainResult> {
    let withheld = withheld_github_source(query, reads)?;
    let next =
        (!withheld.leads.is_empty()).then(|| Value::Object(withheld.leads.into_iter().collect()));
    Some(DomainResult::failure(
        withheld.code,
        withheld.message,
        withheld.hints,
        next,
    ))
}

/// A failed local capture as a classification error, with the reader's own
/// code, message, hints and leads (`viewTree`, `findFile`, `read`).
pub(super) fn local_capture_failure(
    result: Box<octocode_tools_shared::source_view::LocalFetchResult>,
) -> octocode_tool_clasify::judgment::ClassificationError {
    let leads = result
        .next
        .as_ref()
        .and_then(|next| serde_json::to_value(next).ok())
        .and_then(|next| next.as_object().cloned())
        .map(|next| next.into_iter().collect())
        .unwrap_or_default();
    octocode_tool_clasify::judgment::ClassificationError {
        leads,
        ..octocode_tool_clasify::judgment::ClassificationError::with_hints(
            result
                .error_code
                .unwrap_or(ErrorCode::ClassificationContextUnavailable),
            result
                .error
                .unwrap_or_else(|| "The local source could not be captured.".into()),
            result.hints,
        )
    }
}

/// The whole-source judgment of every file a row served as written cites:
/// the query's `path` and every `path` its data states, named as rows name
/// them ([`octocode_runtime_base::response::paths::shown_paths`]): from the
/// row's `root` when it states one (an allowed root outside the workspace, a
/// clone), else from the workspace; a `path` inside an object that states
/// its own is also tried against it. Each a regular file the read policy
/// admits, read whole as a structureSearch parse or a language server sync
/// reads it.
fn judged_sources(
    query: &Value,
    data: &Value,
    paths: &PathPolicy,
    security: &ContentSecurity,
) -> Vec<octocode_runtime_base::security::JudgedText> {
    fn cited(value: &Value, root: Option<&Path>, parent: Option<&Path>, out: &mut Vec<PathBuf>) {
        match value {
            Value::Object(fields) => {
                let own = fields.get("path").and_then(Value::as_str).map(Path::new);
                if let Some(path) = own {
                    out.push(root.map_or_else(|| path.to_path_buf(), |root| root.join(path)));
                    if let Some(parent) = parent {
                        out.push(parent.join(path));
                    }
                }
                let below = own.map(|path| match parent {
                    Some(parent) => parent.join(path),
                    None => root.map_or_else(|| path.to_path_buf(), |root| root.join(path)),
                });
                for field in fields.values() {
                    cited(field, root, below.as_deref().or(parent), out);
                }
            }
            Value::Array(items) => {
                for item in items {
                    cited(item, root, parent, out);
                }
            }
            _ => {}
        }
    }
    let mut cited_paths = Vec::new();
    cited(query, None, None, &mut cited_paths);
    let root = data["root"].as_str().map(Path::new);
    cited(data, root, None, &mut cited_paths);
    let limit = octocode_lsp::MAX_LSP_SOURCE_BYTES
        .max(u64::try_from(security.limits().whole_source).unwrap_or(u64::MAX));
    let mut seen = std::collections::BTreeSet::new();
    cited_paths
        .into_iter()
        .filter_map(|path| paths.validate_read(&path).ok())
        .map(|validated| validated.canonical)
        .filter(|canonical| seen.insert(canonical.clone()))
        .filter_map(|canonical| {
            let bytes = octocode_engine::text::read_source(&canonical, limit)
                .ok()?
                .bytes;
            let text =
                octocode_engine::text::admit(&bytes, octocode_engine::text::Decoding::Lenient)
                    .ok()?
                    .text;
            let judged =
                octocode_tools_shared::judged_rows::judged_text(&text, &canonical, security);
            judged.is_redacted().then_some(judged)
        })
        .collect()
}

#[cfg(test)]
mod tests;
