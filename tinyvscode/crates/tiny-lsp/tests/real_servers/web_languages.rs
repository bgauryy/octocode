//! Real-server verification for TypeScript, TSX, JavaScript (`typescript-language-server`),
//! JSON, HTML, CSS (`vscode-langservers-extracted`), YAML (`yaml-language-server`), and
//! Shell / Zsh (`bash-language-server`).

use tiny_lsp::position_of;

use crate::all_languages::scratch_node_bin;
use crate::support::{Session, answer, base, diagnostics_until, index_of, installed, until};

#[test]
#[ignore = "needs typescript-language-server; run with --ignored"]
fn typescript_tsx_and_javascript() {
    let Some(tsls) = installed(
        &scratch_node_bin("typescript-language-server"),
        "typescript-language-server",
    ) else {
        return;
    };
    let base = base();
    let project = tempfile::Builder::new()
        .prefix("ts-")
        .tempdir_in(&base)
        .unwrap();
    let root = project.path().to_path_buf();
    std::fs::write(
        root.join("tsconfig.json"),
        r#"{"compilerOptions":{"strict":true,"jsx":"preserve","allowJs":true,"checkJs":true}}"#,
    )
    .unwrap();
    let mut session = Session::start(&tsls, &["--stdio"], &root, base.join("tsls"));

    let math_file = root.join("math.ts");
    let math_text = "export function multiply(left: number, right: number): number {\n\
                     \x20   return left * right;\n\
                     }\n\
                     const badCount: number = \"wrong\";\n\
                     export const good = multiply(3, 4);\n";
    std::fs::write(&math_file, math_text).unwrap();
    session
        .server()
        .open(&math_file, "typescript", math_text)
        .unwrap();
    let diags = diagnostics_until(&session.reports, &math_file, |d| !d.is_empty());
    assert!(diags.iter().any(|d| d.line == 4));

    let hover_pos = position_of(math_text, index_of(math_text, "multiply(3", 2));
    let (hover, _) = until("TS hover", || {
        let srv = session.server();
        answer(|tx| srv.hover(&math_file, hover_pos, move |r| drop(tx.send(r))))
            .and_then(|r| r.ok().flatten())
            .filter(|h| h.markdown.contains("multiply"))
    });
    assert!(hover.markdown.contains("number"));

    let react_file = root.join("View.tsx");
    let react_text = "import { multiply } from './math';\nexport const badge = multiply(2, 5);\n";
    std::fs::write(&react_file, react_text).unwrap();
    session
        .server()
        .open(&react_file, "typescriptreact", react_text)
        .unwrap();
    let call_pos = position_of(react_text, index_of(react_text, "multiply(2", 2));
    let (loc, _) = until("TSX cross-file definition", || {
        session
            .server()
            .definition(&react_file, call_pos.line + 1, call_pos.character + 1)
            .ok()
            .flatten()
    });
    assert_eq!(
        loc.path.canonicalize().unwrap(),
        math_file.canonicalize().unwrap()
    );

    let script_file = root.join("helper.js");
    let script_text =
        "export function greetUser(name) { return 'hi ' + name; }\ngreetUser('Ada');\n";
    std::fs::write(&script_file, script_text).unwrap();
    session
        .server()
        .open(&script_file, "javascript", script_text)
        .unwrap();
    let js_pos = position_of(script_text, index_of(script_text, "greetUser('Ada'", 2));
    let (js_loc, _) = until("JS definition", || {
        session
            .server()
            .definition(&script_file, js_pos.line + 1, js_pos.character + 1)
            .ok()
            .flatten()
    });
    assert_eq!(js_loc.line, 1);

    session.server().close(&script_file).unwrap();
    session.server().close(&react_file).unwrap();
    session.server().close(&math_file).unwrap();
}

#[test]
#[ignore = "needs json/css/html/yaml/bash servers; run with --ignored"]
fn json_css_html_yaml_and_shell_servers() {
    let base = base();
    for (bin, args, file_name, lang_id, src, bad_src) in [
        (
            "vscode-json-language-server",
            &["--stdio"][..],
            "data.json",
            "json",
            "{\n  \"name\": \"tinyeditor\",\n  \"fast\": true\n}\n",
            "{\n  \"broken\": \n}\n",
        ),
        (
            "vscode-css-language-server",
            &["--stdio"][..],
            "style.css",
            "css",
            ".card { color: #ffffff; display: flex; }\n",
            ".card { color: ; }\n",
        ),
        (
            "vscode-html-language-server",
            &["--stdio"][..],
            "index.html",
            "html",
            "<!doctype html><html><body><h1>Hello</h1></body></html>\n",
            "",
        ),
        (
            "yaml-language-server",
            &["--stdio"][..],
            "config.yaml",
            "yaml",
            "service:\n  port: 8080\n",
            "service:\n  port: [unclosed\n",
        ),
        (
            "bash-language-server",
            &["start"][..],
            "deploy.zsh",
            "shellscript",
            "#!/usr/bin/env zsh\ngreet_target() {\n  echo \"$1\"\n}\ngreet_target world\n",
            "",
        ),
    ] {
        let Some(binary) = installed(&scratch_node_bin(bin), bin) else {
            continue;
        };
        let scratch = tempfile::Builder::new()
            .prefix(&format!("{lang_id}-"))
            .tempdir_in(&base)
            .unwrap();
        let root = scratch.path().to_path_buf();
        let mut session = Session::start(&binary, args, &root, base.join(bin));
        assert!(
            session.server().capabilities().completion.is_some(),
            "{bin} must advertise completionProvider"
        );
        let fpath = root.join(file_name);
        std::fs::write(&fpath, src).unwrap();
        session.server().open(&fpath, lang_id, src).unwrap();
        let _ = until(&format!("{bin} documentSymbol"), || {
            let srv = session.server();
            answer(|tx| srv.document_symbols(&fpath, move |r| drop(tx.send(r))))?
                .ok()
                .filter(|syms| !syms.is_empty() || lang_id == "html")
        });
        if !bad_src.is_empty() {
            session.server().change(&fpath, bad_src).unwrap();
            let diags = diagnostics_until(&session.reports, &fpath, |d| !d.is_empty());
            assert!(!diags.is_empty(), "{bin} reported syntax error");
        }
        session.server().close(&fpath).unwrap();
    }
}
