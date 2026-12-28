//! A component is a host file, not a JS module. Extract its script without
//! treating template expressions, comments or script-looking strings as code.
use super::FactProvider;
use crate::signatures::{extractor, js_oxc};
use octocode_engine::graph::GraphFactsDocument;
use octocode_engine::text::analysis::{AnalysisOperation, Producer, SourceError, SourceTemplates};
use octocode_engine::types::GrammarFactCapabilities;
use tree_sitter::Node;

pub(super) const PROVIDER: FactProvider = FactProvider {
    id: "component-script",
    name: "Vue/Svelte scripts",
    version: "1",
    extensions: &["vue", "svelte"],
    capabilities: GrammarFactCapabilities {
        declarations: true,
        imports: true,
        exports: true,
        calls: true,
        heritage: false,
    },
    extract,
};

fn dialect(tag: Node<'_>, source: &str) -> Option<&'static str> {
    let mut lang = None;
    let mut cursor = tag.walk();
    for attr in tag
        .named_children(&mut cursor)
        .filter(|n| n.kind() == "attribute")
    {
        let name = source.get(attr.named_child(0)?.byte_range())?;
        if name.eq_ignore_ascii_case("src") {
            return None;
        }
        if !name.eq_ignore_ascii_case("lang") && !name.eq_ignore_ascii_case("type") {
            continue;
        }
        let value = source
            .get(attr.named_child(1)?.byte_range())?
            .trim_matches(['\'', '"']);
        if name.eq_ignore_ascii_case("type") {
            if !matches!(
                value,
                "module" | "text/javascript" | "application/javascript"
            ) {
                return None;
            }
        } else {
            if lang.is_some() {
                return None;
            }
            lang = Some(match value {
                "ts" | "typescript" => "ts",
                "tsx" => "tsx",
                "js" | "javascript" => "js",
                "jsx" => "jsx",
                _ => return None,
            });
        }
    }
    Some(lang.unwrap_or("js"))
}

fn script(source: &str) -> Option<(String, &'static str)> {
    let tree = extractor::parse_until_stopped(
        source,
        &tree_sitter_html::LANGUAGE.into(),
        &extractor::is_stopped,
    )
    .ok()?;
    let root = tree.root_node();
    let mut cursor = root.walk();
    let mut scripts = root
        .named_children(&mut cursor)
        .filter(|n| n.kind() == "script_element");
    let Some(script) = scripts.next() else {
        return (!root.has_error()).then(|| (String::new(), "js"));
    };
    // Module and instance scripts have different scopes. Report incomplete
    // extraction instead of inventing links between them.
    if scripts.next().is_some() || script.has_error() {
        return None;
    }
    let tag = script.named_child(0)?;
    let language = dialect(tag, source)?;
    let end =
        script.named_child(u32::try_from(script.named_child_count().checked_sub(1)?).ok()?)?;
    if tag.kind() != "start_tag" || end.kind() != "end_tag" || end.is_missing() {
        return None;
    }
    // Preserve UTF-8 byte offsets, UTF-16 columns and line terminators.
    // NBSP and IDEOGRAPHIC SPACE are whitespace of 2 and 3 bytes. A pair of
    // NBSPs has the same byte and UTF-16 lengths as a supplementary scalar.
    let mut text = String::with_capacity(end.start_byte());
    for ch in source.get(..tag.end_byte())?.chars() {
        match ch {
            '\n' | '\r' | '\u{2028}' | '\u{2029}' => text.push(ch),
            _ => match ch.len_utf8() {
                1 => text.push(' '),
                2 => text.push('\u{a0}'),
                3 => text.push('\u{3000}'),
                _ => text.push_str("\u{a0}\u{a0}"),
            },
        }
    }
    text.push_str(source.get(tag.end_byte()..end.start_byte())?);
    Some((text, language))
}

fn extract(
    source: &str,
    file: &str,
    operation: AnalysisOperation,
) -> Result<Option<GraphFactsDocument>, SourceError> {
    let Some((text, dialect)) = script(source) else {
        return Ok(None);
    };
    let digest = octocode_engine::digest::sha256(text.as_bytes());
    let result = match operation {
        AnalysisOperation::GraphFacts => {
            js_oxc::try_extract_graph_facts_as(&text, &digest, file, Some(dialect))
                .ok()
                .map(|extraction| extraction.facts)
        }
        AnalysisOperation::Declarations => {
            js_oxc::try_extract_declarations_as(&text, &digest, file, Some(dialect)).ok()
        }
        _ => None,
    };
    let Some(mut facts) = result else {
        return Ok(None);
    };
    facts.source_templates = SourceTemplates::new(
        source,
        Producer::new(PROVIDER.id, PROVIDER.version),
        operation,
    )?;
    facts.source_digest = facts
        .source_templates
        .root_digest()
        .unwrap_or_default()
        .to_owned();
    Ok(Some(facts))
}
