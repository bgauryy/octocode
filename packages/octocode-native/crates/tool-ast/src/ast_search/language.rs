//! The grammar a single file parses under: the requested language checked
//! against the file's extension, shared extensions (`.h` under C++), and the
//! note that names a C++ header parsed as C.

use octocode_contract_types::ErrorCode;

use octocode_runtime_base::response::result::ToolError;
use octocode_syntax::signatures::languages::{missing_family_grammar, missing_optional_grammar};
use octocode_tools_shared::display_name;

pub(super) fn empty_registry_hint() -> Option<&'static str> {
    let registry = octocode_syntax::signatures::languages::RegistryView::installed();
    octocode_tools_shared::empty_registry_hint(registry)
}

pub(super) fn require_installed_parser() -> Result<(), ToolError> {
    if let Some(message) = empty_registry_hint() {
        return Err(ToolError::new(ErrorCode::LanguageUnsupported, message));
    }
    Ok(())
}

pub(super) fn omitted_parser(name: &str) -> ToolError {
    let mut message = format!(
        "This build omits the optional {name} grammar. Use a build with --grammar {name}, or use localFetch for text."
    );
    if name != "asm" {
        message.push_str(" For a symbol outline in a trusted workspace, try lspSearch with operation documentSymbols if a language server is available.");
    }
    ToolError::new(ErrorCode::LanguageUnsupported, message)
}

/// The parser of a file whose extension the selected family shares with
/// another grammar (`.h` is C's, and C++'s family parses it too), as the
/// grammar registry decides; `None` when the file's own extension decides.
pub(super) fn shared_extension_parser(
    path: &std::path::Path,
    selector: Option<&str>,
) -> Option<String> {
    let selector = selector?;
    let path = path.to_string_lossy();
    let extension = octocode_engine::text::extension_of(&path, true, "");
    let parser = octocode_syntax::signatures::languages::parser_for_path(selector, &path);
    (octocode_syntax::signatures::languages::parses_path(selector, &path) && parser != extension)
        .then_some(parser)
}

/// The parser extension of a single file whose own extension does not pick
/// the requested grammar: a shared extension parsed by the selected family
/// (`.h` under C++), and the grammar's own extension for a file whose
/// extension selects no grammar (an extensionless script, a `.txt`).
/// `None`: the file's extension decides.
pub(super) fn parser_override(path: &std::path::Path, selector: Option<&str>) -> Option<String> {
    if let Some(parser) = shared_extension_parser(path, selector) {
        return Some(parser);
    }
    let language = selector?;
    if registered(path).is_some() {
        return None;
    }
    octocode_tools_shared::ast_rule::primary_extension(language).or_else(|| {
        octocode_syntax::signatures::languages::RegistryView::installed()
            .select_one(language)
            .and_then(|entry| {
                entry
                    .extensions()
                    .first()
                    .map(|extension| (*extension).to_owned())
            })
    })
}

pub(super) fn registered(
    path: &std::path::Path,
) -> Option<octocode_syntax::signatures::languages::RegistryEntry<'static>> {
    let extension = octocode_engine::text::extension_of(&path.to_string_lossy(), true, "");
    octocode_syntax::signatures::languages::RegistryView::installed().find(&extension)
}

/// A single file whose name selects no grammar, sent without `parser`, is
/// the caller's to correct (`languageRequired`): `parser` names the grammar
/// it is written in, as a match of it says in its empty row. A document
/// format (Markdown, JSON, YAML, TOML) is not: its operations say what reads
/// it, and a file of a known grammar decides by that grammar. The read of its
/// text names the file as the caller did (`given`).
pub(super) fn require_grammar(
    path: &std::path::Path,
    given: &str,
    selector: Option<&str>,
) -> Result<(), ToolError> {
    if selector.is_some()
        || registered(path).is_some()
        || octocode_runtime_base::content::DocumentFormat::of(&path.to_string_lossy()).is_some()
    {
        return Ok(());
    }
    let extension = extension_label(path);
    let mut error = match missing_optional_grammar(&extension) {
        Some(name) => omitted_parser(name),
        None if let Some(hint) = empty_registry_hint() => {
            ToolError::new(ErrorCode::LanguageUnsupported, hint)
        }
        None => ToolError::new(
            ErrorCode::LanguageRequired,
            format!(
                "No grammar inferred for {} ({extension}). Set parser to the source grammar.",
                display_name(path),
            ),
        ),
    };
    if let Some(read) = super::output::unsupported_read(given) {
        error.calls = Some(Box::new(serde_json::json!({ "read": read })));
    }
    Err(error)
}

/// A file's extension as a message names it: `.ts`, or `no extension`.
pub(super) fn extension_label(path: &std::path::Path) -> String {
    match octocode_engine::text::extension_of(&path.to_string_lossy(), true, "").as_str() {
        "" => "no extension".to_owned(),
        extension => format!(".{extension}"),
    }
}

pub(super) fn validate_file_language(
    path: &std::path::Path,
    selector: Option<&str>,
    operation: octocode_engine::text::analysis::AnalysisOperation,
) -> Result<(), ToolError> {
    validate_registered_language(
        path,
        selector,
        operation,
        octocode_syntax::signatures::languages::RegistryView::installed(),
    )
}

fn validate_registered_language(
    path: &std::path::Path,
    selector: Option<&str>,
    operation: octocode_engine::text::analysis::AnalysisOperation,
    registry: octocode_syntax::signatures::languages::RegistryView<'_>,
) -> Result<(), ToolError> {
    let extension = octocode_engine::text::extension_of(&path.to_string_lossy(), true, "");
    let registered = registry.find(&extension);
    if registered.is_none()
        && let Some(language) = selector
        && let Some(name) = missing_family_grammar(language, &extension)
    {
        return Err(omitted_parser(name));
    }
    let operation_name = match operation {
        octocode_engine::text::analysis::AnalysisOperation::StructuralSearch => "structural search",
        octocode_engine::text::analysis::AnalysisOperation::SyntaxTree => "syntax trees",
        octocode_engine::text::analysis::AnalysisOperation::SignatureOutline => {
            "signature outlines"
        }
        octocode_engine::text::analysis::AnalysisOperation::Declarations => "declarations",
        octocode_engine::text::analysis::AnalysisOperation::GraphFacts => "graph facts",
    };
    if let Some(language) = selector {
        if language.trim().is_empty() || matches!(language, ".") {
            return Err(ToolError::new(
                ErrorCode::LanguageUnsupported,
                "language must name a registered grammar.",
            ));
        }
        let provider = registry.select_one(language);
        if !registry
            .select(language)
            .any(|entry| entry.admits(operation))
            && !provider.is_some_and(|entry| entry.admits(operation))
        {
            if provider.is_none()
                && let Some(name) = missing_optional_grammar(language)
            {
                return Err(omitted_parser(name));
            }
            return Err(ToolError::new(
                if provider.is_some() {
                    ErrorCode::CapabilityUnavailable
                } else {
                    ErrorCode::LanguageUnsupported
                },
                format!("language \"{language}\" has no registered provider for {operation_name}."),
            ));
        }
        // Only an extension of another grammar contradicts `parser`; one
        // that selects no grammar is parsed as `parser`, and any spelling
        // of the file's own grammar (`.cc` for a `.hpp`) reads it.
        if !octocode_syntax::signatures::languages::parses_path(language, &path.to_string_lossy())
            && let Some(entry) = registered
            && !provider.is_some_and(|selected| selected.extensions() == entry.extensions())
        {
            let grammar = match entry {
                octocode_syntax::signatures::languages::RegistryEntry::Grammar(entry) => {
                    entry.name.to_ascii_lowercase()
                }
                octocode_syntax::signatures::languages::RegistryEntry::Facts(entry) => {
                    entry.name.to_owned()
                }
            };
            return Err(ToolError::new(
                ErrorCode::LanguageMismatch,
                format!(
                    "{} has the {grammar} extension {}, not {language}; omit parser or set it to {grammar}.",
                    display_name(path),
                    extension_label(path)
                ),
            ));
        }
    } else if operation == octocode_engine::text::analysis::AnalysisOperation::StructuralSearch
        && registered.is_none()
        && let Some(name) = missing_optional_grammar(&extension)
    {
        return Err(omitted_parser(name));
    } else if registered.is_some_and(|entry| !entry.admits(operation)) {
        return Err(ToolError::new(
            ErrorCode::CapabilityUnavailable,
            format!(
                "No registered {operation_name} provider supports {}.",
                display_name(path)
            ),
        ));
    }
    Ok(())
}

/// Diagnostic code of [`cpp_header_note`].
pub(super) const CPP_HEADER_NOTE: &str = "structural.header.cpp";

/// A `.h` parsed as C (no `parser`) whose source is C++: the C parse has
/// syntax errors the C++ one has not, or reads a C++ keyword (`class`,
/// `namespace`, …) as a name, so its declarations are misread. The note
/// suggests the C++ parser.
pub(super) fn cpp_header_note(
    path: &std::path::Path,
    selector: Option<&str>,
    source: &str,
) -> Option<String> {
    if selector.is_some()
        || octocode_engine::text::extension_of(&path.to_string_lossy(), true, "") != "h"
    {
        return None;
    }
    // An optional note: a parser panic leaves the row's matches intact.
    header_parse_note(path, source)
}

fn header_parse_note(path: &std::path::Path, source: &str) -> Option<String> {
    let errors = |language| octocode_syntax::structural::count_syntax_errors(source, language);
    let repair = "set parser:\"cpp\" (parserGlobs for a directory).";
    let c = errors("c")?;
    // A clean C parse is misread C++ only through a keyword it reads as a
    // name, so a source spelling none needs no C++ parse.
    if c == 0
        && !CPP_KEYWORD_NAMES
            .iter()
            .any(|keyword| source.contains(keyword))
    {
        return None;
    }
    let cpp = errors("cpp")?;
    if c > cpp {
        return Some(format!(
            "{} parses as C with {c} syntax error(s) and as C++ with {cpp}; {repair}",
            display_name(path)
        ));
    }
    if cpp > 0 {
        return None;
    }
    let keyword = octocode_syntax::structural::search_detailed(
        source,
        &path.to_string_lossy(),
        Some("c"),
        None,
        Some(&cpp_keyword_names_rule()),
    )
    .matches
    .into_iter()
    .next()?
    .text;
    Some(format!(
        "{} spells C++ `{keyword}`, which the C parser reads as a name; {repair}",
        display_name(path)
    ))
}

/// C++ keywords the C grammar parses as type or variable names.
const CPP_KEYWORD_NAMES: [&str; 10] = [
    "class",
    "namespace",
    "template",
    "typename",
    "virtual",
    "public",
    "private",
    "protected",
    "operator",
    "using",
];

/// The rule for [`CPP_KEYWORD_NAMES`] spelled as a C type or variable name.
fn cpp_keyword_names_rule() -> serde_json::Value {
    serde_json::json!({
        "any": [{"kind": "type_identifier"}, {"kind": "identifier"}],
        "regex": format!("^({})$", CPP_KEYWORD_NAMES.join("|"))
    })
}

#[cfg(test)]
mod capability_tests;
