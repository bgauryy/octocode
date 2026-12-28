use super::*;

#[test]
fn flow_pragma_must_be_a_word_not_a_package_prefix() {
    assert!(is_flow_source("// @flow strict\nconst a = 1;\n", "js"));
    assert!(is_flow_source("/* @flow */ const a = 1;\n", "cjs"));
    assert!(!is_flow_source(
        "// see @flowjs/flow.js\nconst a = require('x');\n",
        "cjs"
    ));
    assert!(!is_flow_source(
        "// @flow-typed stubs\nconst a = 1;\n",
        "js"
    ));
}

#[test]
fn flow_sources_are_detected_by_pragma_or_flow_only_statements() {
    assert!(is_flow_source("/**\n * @flow\n */\nconst a = 1;\n", "js"));
    assert!(is_flow_source("import type {A} from 'a';\n", "jsx"));
    assert!(is_flow_source(
        "const a = 1;\nexport type B = number;\n",
        "mjs"
    ));
    assert!(!is_flow_source("const a = 1;\n", "js"));
    assert!(!is_flow_source("// @flow\n", "ts"), "TS is never Flow");
    assert_eq!(grammar_extension("// @flow\n", "js"), "tsx");
    assert_eq!(grammar_extension("const a = 1;\n", "js"), "js");
    assert_eq!(grammar_extension("int f(void);\n", "h"), "h");
}

#[test]
fn typescript_definition_paths_follow_oxc_source_type() {
    use std::path::Path;
    for decl in [
        "index.d.ts",
        "pkg/types.d.mts",
        "pkg/types.d.cts",
        "styles/button.d.css.ts",
    ] {
        assert!(
            is_typescript_definition_path(Path::new(decl)),
            "{decl} must be recognized as a TypeScript declaration file"
        );
    }
    for non_decl in [
        "d.ts",
        "src/index.ts",
        "src/view.tsx",
        "src/index.js",
        "README.md",
    ] {
        assert!(
            !is_typescript_definition_path(Path::new(non_decl)),
            "{non_decl} must not be classified as a TypeScript declaration file"
        );
    }
}
