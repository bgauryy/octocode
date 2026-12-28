use super::*;
#[cfg(feature = "tree-sitter-asm")]
use crate::signatures::languages::PatternExpando;

/// The grammars behind cargo features, each in the literal behind its
/// `#[cfg]`, so the list is one expression with no mutable binding.
pub(super) fn feature_languages() -> impl Iterator<Item = LanguageEntry> {
    let entries: Vec<Option<LanguageEntry>> = vec![
        #[cfg(feature = "tree-sitter-asm")]
        ASM.language().map(|language| LanguageEntry {
            compact_operation: false,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: ASM.name,
            call_adapter: Some(CallAdapter::Asm),
            visibility_adapter: VisibilityAdapter::None,
            export_forwarding_node: None,
            argument_adapter: None,
            test_frameworks: &[],
            fact_capabilities: MODULE_FACTS,
            pattern_syntax: PatternSyntax {
                expando: PatternExpando::Prefix {
                    single: "__OCTO_MV_S_",
                    multi: "__OCTO_MV_M_",
                },
                ..PatternSyntax::DEFAULT
            },
            selector_aliases: ASM.aliases,
            extensions: ASM.extensions,
            also_parses: &[],
            // No built-in semantic server is claimed. The language id still
            // enables syntax anchoring when a trusted custom server is used.
            language_id: Some(ASM.id),
            language,
            comment_style: CommentStyle::Asm,
        }),
        // Scala: function bodies stripped; class/object/trait bodies kept so
        // member signatures remain visible (mirrors Java/TS behaviour).
        #[cfg(feature = "tree-sitter-scala")]
        SCALA.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: SCALA.name,
            call_adapter: Some(CallAdapter::Scala),
            visibility_adapter: VisibilityAdapter::Scala,
            export_forwarding_node: Some("export_declaration"),
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::Scala),
            test_frameworks: &[],
            fact_capabilities: HERITAGE_FACTS,
            pattern_syntax: PatternSyntax::DEFAULT,
            selector_aliases: SCALA.aliases,
            extensions: SCALA.extensions,
            also_parses: &[],
            language_id: Some(SCALA.id),
            language,
            comment_style: CommentStyle::C,
        }),
        #[cfg(feature = "tree-sitter-cpp")]
        CPP.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: CPP.name,
            call_adapter: Some(CallAdapter::CFamily),
            visibility_adapter: VisibilityAdapter::CFamily,
            export_forwarding_node: None,
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::CFamily),
            test_frameworks: &["googletest"],
            fact_capabilities: HERITAGE_FACTS,
            pattern_syntax: PatternSyntax::C_FAMILY,
            selector_aliases: CPP.aliases,
            // Headers (`.hh`, `.hxx`), included implementation files
            // (`.inl`, `.ipp`, `.tpp`) and module units (`.cppm`, `.ixx`).
            // `.mm` stays out: this grammar does not parse Objective-C.
            extensions: CPP.extensions,
            also_parses: &["h"],
            language_id: Some(CPP.id),
            language,
            comment_style: CommentStyle::C,
        }),
        #[cfg(feature = "tree-sitter-cuda")]
        CUDA.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: CUDA.name,
            call_adapter: Some(CallAdapter::CFamily),
            visibility_adapter: VisibilityAdapter::CFamily,
            export_forwarding_node: None,
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::CFamily),
            test_frameworks: &["googletest"],
            fact_capabilities: HERITAGE_FACTS,
            pattern_syntax: PatternSyntax::C_FAMILY,
            selector_aliases: CUDA.aliases,
            extensions: CUDA.extensions,
            also_parses: &[],
            language_id: Some(CUDA.id),
            language,
            comment_style: CommentStyle::C,
        }),
        #[cfg(feature = "tree-sitter-c-sharp")]
        C_SHARP.language().map(|language| LanguageEntry {
            compact_operation: true,
            structural_operation: true,
            syntax_tree_operation: true,
            outline_operation: true,
            name: C_SHARP.name,
            call_adapter: Some(CallAdapter::CSharp),
            visibility_adapter: VisibilityAdapter::CSharp,
            export_forwarding_node: None,
            argument_adapter: Some(crate::signatures::arguments::ArgumentAdapter::CSharp),
            test_frameworks: &[],
            fact_capabilities: HERITAGE_FACTS,
            pattern_syntax: PatternSyntax {
                member_context: true,
                ..PatternSyntax::DEFAULT
            },
            selector_aliases: C_SHARP.aliases,
            extensions: C_SHARP.extensions,
            also_parses: &[],
            language_id: Some(C_SHARP.id),
            language,
            comment_style: CommentStyle::C,
        }),
        direct_language(&BASH, CommentStyle::Hash),
        direct_language(&PHP, CommentStyle::C),
        direct_language(&KOTLIN, CommentStyle::C),
        direct_language(&POWERSHELL, CommentStyle::Hash),
    ];
    entries.into_iter().flatten()
}

/// These parsers recognize direct named calls. They do not infer argument
/// references, receiver dispatch, inheritance, or dynamic module paths.
fn direct_language(spec: &Selector, comment_style: CommentStyle) -> Option<LanguageEntry> {
    Some(LanguageEntry {
        compact_operation: false,
        structural_operation: true,
        syntax_tree_operation: true,
        outline_operation: true,
        name: spec.name,
        call_adapter: Some(CallAdapter::Direct),
        visibility_adapter: VisibilityAdapter::Module,
        export_forwarding_node: None,
        argument_adapter: None,
        test_frameworks: &[],
        fact_capabilities: MODULE_FACTS,
        pattern_syntax: PatternSyntax::DEFAULT,
        selector_aliases: spec.aliases,
        extensions: spec.extensions,
        also_parses: &[],
        language_id: Some(spec.id),
        language: spec.language()?,
        comment_style,
    })
}
