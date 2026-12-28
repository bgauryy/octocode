use super::*;
use octocode_engine::text::analysis::AnalysisOperation;
use octocode_syntax::signatures::languages::{FactProvider, RegistryView};
#[test]
fn a_known_provider_without_the_requested_operation_is_distinct_from_an_unknown_language() {
    let providers = [FactProvider {
        id: "heldout-declarations",
        version: "1",
        name: "declfixture",
        extensions: &["declfixture"],
        capabilities: octocode_engine::types::GrammarFactCapabilities {
            declarations: true,
            calls: false,
            imports: false,
            exports: false,
            heritage: false,
        },
        extract: |_, _, _| Ok(None),
    }];
    let registry = RegistryView::new(&[], &providers).expect("registry");
    assert!(octocode_tools_shared::empty_registry_hint(registry).is_none());
    let path = std::path::Path::new("example.declfixture");
    for selector in [None, Some("declfixture")] {
        assert!(
            validate_registered_language(path, selector, AnalysisOperation::Declarations, registry)
                .is_ok()
        );
        for operation in [
            AnalysisOperation::SyntaxTree,
            AnalysisOperation::StructuralSearch,
            AnalysisOperation::SignatureOutline,
        ] {
            assert_eq!(
                validate_registered_language(path, selector, operation, registry)
                    .expect_err("unsupported operation")
                    .code,
                ErrorCode::CapabilityUnavailable
            );
        }
    }
    assert_eq!(
        validate_registered_language(
            path,
            Some("missing"),
            AnalysisOperation::Declarations,
            registry
        )
        .expect_err("unknown provider")
        .code,
        ErrorCode::LanguageUnsupported
    );
}

#[test]
fn omitted_grammars_offer_a_build_and_text_recovery_without_claiming_lsp_parses_trees() {
    for name in ["cpp", "c-sharp", "cuda", "scala", "rust", "asm"] {
        let error = omitted_parser(name);
        assert_eq!(error.code, ErrorCode::LanguageUnsupported);
        assert!(error.message.contains(&format!("--grammar {name}")));
        assert!(error.message.contains("localFetch"));
        assert_eq!(error.message.contains("documentSymbols"), name != "asm");
        assert_eq!(error.message.contains("trusted workspace"), name != "asm");
    }
}

#[test]
fn no_registry_recommends_a_build_instead_of_a_parser_override() {
    let empty = RegistryView::new(&[], &[]).expect("empty registry");
    let hint = octocode_tools_shared::empty_registry_hint(empty).expect("build guidance");
    assert!(hint.contains("--all-grammars"));
    assert!(hint.contains("localSearch"));
    assert!(!hint.contains("parserGlobs"));
}
