use super::*;

impl<T> EntryEvaluator<'_, T> {
    pub(super) fn provider_facts(
        &self,
        provider: &crate::signatures::languages::FactProvider,
        admitted: &octocode_engine::text::analysis::AdmittedSource<'_>,
        relative_path: &str,
        parser: Option<&str>,
        content_digest: &str,
        operation: AnalysisOperation,
    ) -> Result<Option<(octocode_engine::graph::GraphFactsTypedEntry, bool)>, GraphScanError> {
        if let Some(entry) = self.reused_facts(admitted, relative_path, parser, content_digest) {
            return Ok(Some((entry, true)));
        }
        Ok(
            (provider.extract)(admitted.text(), relative_path, operation)
                .map_err(GraphScanError::Source)?
                .map(|facts| {
                    (
                        octocode_engine::graph::GraphFactsTypedEntry {
                            relative_path: relative_path.into(),
                            content_digest: content_digest.into(),
                            source_stamp: None,
                            facts,
                            reference_counts: Vec::new(),
                        },
                        false,
                    )
                }),
        )
    }

    pub(super) fn reused_facts(
        &self,
        admitted: &octocode_engine::text::analysis::AdmittedSource<'_>,
        relative_path: &str,
        parser: Option<&str>,
        content_digest: &str,
    ) -> Option<octocode_engine::graph::GraphFactsTypedEntry> {
        match self.source {
            FactsSource::CachedGraph(reuse) => {
                let context = super::super::GraphFactsReuseContext {
                    relative_path,
                    content_digest,
                    source_digest: admitted.text_digest(),
                    parser,
                };
                reuse(&context).filter(|entry| context.accepts(entry))
            }
            _ => None,
        }
    }

    /// The file's facts, freshly extracted unless the caller supplies a
    /// checkpoint validated against the admitted source.
    pub(super) fn extract_facts(
        &self,
        admitted: &octocode_engine::text::analysis::AdmittedSource<'_>,
        relative_path: &str,
        parser: Option<&str>,
        content_digest: &str,
    ) -> Option<(crate::signatures::GraphFactsExtraction, bool)> {
        let checkpoint = self.reused_facts(admitted, relative_path, parser, content_digest);
        let reused = checkpoint.is_some();
        let extraction = if let Some(checkpoint) = checkpoint {
            Some(crate::signatures::GraphFactsExtraction {
                facts: checkpoint.facts,
                reference_counts: checkpoint.reference_counts,
            })
        } else {
            // Bulk graph builds scan each file once; bypass `HOT_TREES` so they
            // never pollute the interactive tree cache or recompute `parse_cost`.
            crate::signatures::graph_facts_extraction_of_with_cache(
                admitted,
                relative_path,
                parser,
                crate::grammar::hot_trees::TreeCacheMode::Bypass,
            )
        };
        Some((extraction?, reused))
    }
}
