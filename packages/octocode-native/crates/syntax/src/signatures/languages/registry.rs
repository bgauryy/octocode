//! The grammar registry: every linked tree-sitter grammar with its
//! extensions, comment style, body-elision query and capabilities.

use std::sync::LazyLock;

use octocode_engine::text::JS_EXTENSIONS;
use octocode_engine::types::GrammarFactCapabilities;

use super::{CommentStyle, LanguageEntry, PatternSyntax};
use crate::signatures::{calls::CallAdapter, visibility::VisibilityAdapter};

const MODULE_FACTS: GrammarFactCapabilities = GrammarFactCapabilities {
    declarations: true,
    calls: true,
    imports: true,
    exports: true,
    heritage: false,
};
const HERITAGE_FACTS: GrammarFactCapabilities = GrammarFactCapabilities {
    heritage: true,
    ..MODULE_FACTS
};

/// Language objects are pre-built once at first use and reused on every
/// subsequent `find_entry` call. `Language` is `Clone + Send + Sync`, so
/// storing it in a `LazyLock<Vec>` is safe and avoids repeated FFI calls
/// per signature extraction.
pub(super) static LANGUAGE_TABLE: LazyLock<Vec<LanguageEntry>> = LazyLock::new(init_language_table);

mod features;
use features::feature_languages;

fn init_language_table() -> Vec<LanguageEntry> {
    javascript_languages()
        .chain(other_languages())
        .chain(feature_languages())
        .collect()
}

/// Keep selectors available to explain missing grammars without loading them.
/// Each entry point is independent, including the two in tree-sitter-typescript.
struct Selector {
    feature: &'static str,
    load: Option<fn() -> tree_sitter::Language>,
    name: &'static str,
    id: &'static str,
    extensions: &'static [&'static str],
    aliases: &'static [&'static str],
}

macro_rules! selectors {
    ($($key:ident, $feature:literal, $name:literal, $id:literal, $ext:expr, $language:expr $(=> $alias:literal)?,)+) => {
        $(const $key: Selector = Selector {
            #[cfg(feature = $feature)]
            load: Some(|| $language.into()),
            #[cfg(not(feature = $feature))]
            load: None,
            feature: $feature, name: $name, id: $id, extensions: $ext, aliases: &[$($alias)?],
        };)+
        const SELECTORS: &[&Selector] = &[$(&$key,)+];
    };
}

selectors! {
    TYPESCRIPT, "tree-sitter-typescript", "TypeScript", "typescript", &["ts", "mts", "cts"], tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
    TSX, "tree-sitter-tsx", "TSX", "typescriptreact", &["tsx"], tree_sitter_typescript::LANGUAGE_TSX => "typescript",
    JAVASCRIPT, "tree-sitter-javascript", "JavaScript", "javascript", JS_EXTENSIONS, tree_sitter_javascript::LANGUAGE,
    PYTHON, "tree-sitter-python", "Python", "python", &["py", "pyi"], tree_sitter_python::LANGUAGE,
    GO, "tree-sitter-go", "Go", "go", &["go"], tree_sitter_go::LANGUAGE,
    RUST, "tree-sitter-rust", "Rust", "rust", &["rs"], tree_sitter_rust::LANGUAGE,
    JAVA, "tree-sitter-java", "Java", "java", &["java"], tree_sitter_java::LANGUAGE,
    C, "tree-sitter-c", "C", "c", &["c", "h"], tree_sitter_c::LANGUAGE,
    ASM, "tree-sitter-asm", "Assembly", "asm", &["asm", "assembly", "s"], tree_sitter_asm::LANGUAGE,
    SCALA, "tree-sitter-scala", "Scala", "scala", &["scala", "sc", "sbt"], tree_sitter_scala::LANGUAGE,
    CPP, "tree-sitter-cpp", "C++", "cpp", &["cpp", "hpp", "cc", "cxx", "hh", "hxx", "inl", "ipp", "tpp", "cppm", "ixx"], tree_sitter_cpp::LANGUAGE,
    CUDA, "tree-sitter-cuda", "CUDA", "cuda", &["cu", "cuh"], tree_sitter_cuda::LANGUAGE,
    BASH, "tree-sitter-bash", "Bash", "shellscript", &["sh", "bash"], tree_sitter_bash::LANGUAGE,
    PHP, "tree-sitter-php", "PHP", "php", &["php"], tree_sitter_php::LANGUAGE_PHP,
    KOTLIN, "tree-sitter-kotlin", "Kotlin", "kotlin", &["kt", "kts"], tree_sitter_kotlin::LANGUAGE,
    POWERSHELL, "tree-sitter-powershell", "PowerShell", "powershell", &["ps1", "psm1"], tree_sitter_powershell::LANGUAGE,
    C_SHARP, "tree-sitter-c-sharp", "C#", "csharp", &["cs"], tree_sitter_c_sharp::LANGUAGE,
}

/// Diagnose an omitted grammar without touching its parser or advertising it.
pub fn missing_optional_grammar(selector: &str) -> Option<&'static str> {
    let selector = selector.trim();
    let selector = selector.strip_prefix('.').unwrap_or(selector);
    let spec = SELECTORS.iter().find(|spec| {
        spec.name.eq_ignore_ascii_case(selector)
            || spec.id.eq_ignore_ascii_case(selector)
            || spec
                .extensions
                .iter()
                .any(|ext| ext.eq_ignore_ascii_case(selector))
    })?;
    spec.missing_flag()
}

/// A family selector can still be registered while the actual file parser
/// is absent. For example, enabling only TSX must not interpret `.ts` as TSX.
pub fn missing_family_grammar(selector: &str, extension: &str) -> Option<&'static str> {
    let spec = SELECTORS.iter().find(|spec| {
        spec.extensions.contains(&extension)
            && (spec.id.eq_ignore_ascii_case(selector)
                || spec
                    .aliases
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(selector)))
    })?;
    spec.missing_flag()
}

impl Selector {
    fn missing_flag(&self) -> Option<&'static str> {
        if self.load.is_some() {
            return None;
        }
        self.feature.strip_prefix("tree-sitter-")
    }

    fn language(&self) -> Option<tree_sitter::Language> {
        self.load.map(|load| load())
    }
}

fn javascript_languages() -> impl Iterator<Item = LanguageEntry> {
    [
        TYPESCRIPT.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: TYPESCRIPT.name,
            call_adapter: Some(CallAdapter::Ordinary),
            visibility_adapter: VisibilityAdapter::EsModule,
            export_forwarding_node: None,
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::JavaScript),
            test_frameworks: &[],
            fact_capabilities: HERITAGE_FACTS,
            pattern_syntax: PatternSyntax::DOLLAR,
            selector_aliases: TYPESCRIPT.aliases,
            // `.mts`/`.cts` are first-class TS (oxc + LSP already treat them so);
            // align signature/structural with that.
            extensions: TYPESCRIPT.extensions,
            also_parses: &[],
            language_id: Some(TYPESCRIPT.id),
            language,
            comment_style: CommentStyle::C,
        }),
        TSX.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: TSX.name,
            call_adapter: Some(CallAdapter::Ordinary),
            visibility_adapter: VisibilityAdapter::EsModule,
            export_forwarding_node: None,
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::JavaScript),
            test_frameworks: &[],
            fact_capabilities: HERITAGE_FACTS,
            pattern_syntax: PatternSyntax::DOLLAR,
            selector_aliases: TSX.aliases,
            extensions: TSX.extensions,
            also_parses: &[],
            language_id: Some(TSX.id),
            language,
            comment_style: CommentStyle::C,
        }),
        JAVASCRIPT.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: JAVASCRIPT.name,
            call_adapter: Some(CallAdapter::Ordinary),
            visibility_adapter: VisibilityAdapter::EsModule,
            export_forwarding_node: None,
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::JavaScript),
            test_frameworks: &[],
            fact_capabilities: HERITAGE_FACTS,
            pattern_syntax: PatternSyntax::DOLLAR,
            selector_aliases: JAVASCRIPT.aliases,
            extensions: JAVASCRIPT.extensions,
            also_parses: &[],
            language_id: Some(JAVASCRIPT.id),
            language,
            comment_style: CommentStyle::C,
        }),
    ]
    .into_iter()
    .flatten()
}

fn other_languages() -> impl Iterator<Item = LanguageEntry> {
    [
        PYTHON.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: PYTHON.name,
            call_adapter: Some(CallAdapter::Python),
            visibility_adapter: VisibilityAdapter::TopLevel,
            export_forwarding_node: None,
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::Python),
            test_frameworks: &[],
            fact_capabilities: HERITAGE_FACTS,
            pattern_syntax: PatternSyntax {
                single_quote_strings: true,
                ..PatternSyntax::DEFAULT
            },
            selector_aliases: PYTHON.aliases,
            // `.pyi` stubs parse with the Python grammar (LSP already maps them).
            extensions: PYTHON.extensions,
            also_parses: &[],
            language_id: Some(PYTHON.id),
            language,
            comment_style: CommentStyle::Hash,
        }),
        GO.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: GO.name,
            call_adapter: Some(CallAdapter::Ordinary),
            visibility_adapter: VisibilityAdapter::Go,
            export_forwarding_node: None,
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::Go),
            test_frameworks: &[],
            fact_capabilities: HERITAGE_FACTS,
            pattern_syntax: PatternSyntax {
                terminated_fragment_kind: Some("call_expression"),
                ..PatternSyntax::DEFAULT
            },
            selector_aliases: GO.aliases,
            extensions: GO.extensions,
            also_parses: &[],
            language_id: Some(GO.id),
            language,
            comment_style: CommentStyle::C,
        }),
        RUST.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: RUST.name,
            call_adapter: Some(CallAdapter::Ordinary),
            visibility_adapter: VisibilityAdapter::Rust,
            export_forwarding_node: None,
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::Rust),
            test_frameworks: &["rust"],
            fact_capabilities: HERITAGE_FACTS,
            pattern_syntax: PatternSyntax {
                terminated_fragment_kind: Some("call_expression"),
                ..PatternSyntax::DEFAULT
            },
            selector_aliases: RUST.aliases,
            extensions: RUST.extensions,
            also_parses: &[],
            language_id: Some(RUST.id),
            language,
            comment_style: CommentStyle::C,
        }),
        JAVA.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: JAVA.name,
            call_adapter: Some(CallAdapter::Java),
            visibility_adapter: VisibilityAdapter::Java,
            export_forwarding_node: None,
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::Java),
            test_frameworks: &[],
            fact_capabilities: HERITAGE_FACTS,
            pattern_syntax: PatternSyntax {
                terminated_fragment_kind: Some("method_invocation"),
                ..PatternSyntax::DOLLAR
            },
            selector_aliases: JAVA.aliases,
            extensions: JAVA.extensions,
            also_parses: &[],
            language_id: Some(JAVA.id),
            language,
            comment_style: CommentStyle::C,
        }),
        C.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: C.name,
            call_adapter: Some(CallAdapter::Ordinary),
            visibility_adapter: VisibilityAdapter::CFamily,
            export_forwarding_node: None,
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::C),
            test_frameworks: &[],
            fact_capabilities: MODULE_FACTS,
            pattern_syntax: PatternSyntax::C_FAMILY,
            selector_aliases: C.aliases,
            extensions: C.extensions,
            also_parses: &[],
            language_id: Some(C.id),
            language,
            comment_style: CommentStyle::C,
        }),
    ]
    .into_iter()
    .flatten()
}
