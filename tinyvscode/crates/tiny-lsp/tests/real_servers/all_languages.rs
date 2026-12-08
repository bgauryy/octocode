//! Real-server verification across C & C++ (`clangd`) and Python (`pylsp` + `ruff` Quick Fix).

use std::path::{Path, PathBuf};

use tiny_lsp::{Position, Range, position_of, utf16_column};

use crate::support::{Session, answer, base, diagnostics_until, home, index_of, installed, until};

pub(crate) fn scratch_node_bin(name: &str) -> Vec<PathBuf> {
    let repo_scratch = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/all-langs-check/node-lsps/node_modules/.bin")
        .join(name);
    vec![
        repo_scratch,
        home().join(".local/bin").join(name),
        PathBuf::from("/opt/homebrew/bin").join(name),
        PathBuf::from("/usr/local/bin").join(name),
    ]
}

#[test]
#[ignore = "needs clangd; run with --ignored"]
fn clangd_c_and_cpp() {
    let Some(program) = installed(
        &[
            PathBuf::from("/usr/bin/clangd"),
            PathBuf::from("/opt/homebrew/opt/llvm/bin/clangd"),
            PathBuf::from("/opt/homebrew/bin/clangd"),
        ],
        "clangd",
    ) else {
        return;
    };
    let base = base();
    let project = tempfile::Builder::new()
        .prefix("clangd-")
        .tempdir_in(&base)
        .unwrap();
    let root = project.path().to_path_buf();
    let mut session = Session::start(&program, &[], &root, base.join("clangd"));
    check_clangd_c(&mut session, &root);
    check_clangd_cpp(&mut session, &root);
}

fn check_clangd_c(session: &mut Session, root: &Path) {
    let c_file = root.join("main.c");
    let c_src = "int add_pair(int alpha, int beta) { return alpha + beta; }\n\
                 int main(void) {\n\
                 \x20   /* 😀 */ int ok = add_pair(2, 3);\n\
                 \x20   /* 😀 */ int bad = \"not_an_int\";\n\
                 \x20   return ok + bad;\n\
                 }\n";
    std::fs::write(&c_file, c_src).unwrap();
    session.server().open(&c_file, "c", c_src).unwrap();
    let _ = diagnostics_until(&session.reports, &c_file, |d| !d.is_empty());

    let hover_pos = position_of(c_src, index_of(c_src, "add_pair(2", 2));
    let (hover, _) = until("clangd C hover", || {
        let srv = session.server();
        answer(|tx| srv.hover(&c_file, hover_pos, move |r| drop(tx.send(r))))
            .and_then(|r| r.ok().flatten())
            .filter(|h| h.markdown.contains("add_pair"))
    });
    assert!(hover.markdown.contains("int"), "{}", hover.markdown);

    let call_idx = index_of(c_src, "add_pair(2", 0);
    let call_pos = position_of(c_src, call_idx);
    let line_txt = c_src.lines().nth(call_pos.line as usize).unwrap();
    let col = utf16_column(line_txt, call_idx - index_of(c_src, line_txt, 0));
    let (loc, _) = until("clangd C definition", || {
        session
            .server()
            .definition(&c_file, call_pos.line + 1, col)
            .ok()
            .flatten()
    });
    assert_eq!(loc.line, 1);

    let sig_src = format!("{c_src}\nvoid caller(void) {{ add_pair(10, ");
    session.server().change(&c_file, &sig_src).unwrap();
    let sig_pos = position_of(&sig_src, sig_src.chars().count());
    let (sig, _) = until("clangd C signatureHelp", || {
        let srv = session.server();
        answer(|tx| srv.signature_help(&c_file, sig_pos, Some(","), move |r| drop(tx.send(r))))?
            .ok()
            .flatten()
    });
    assert_eq!(sig.active_parameter, Some(1));
    session.server().close(&c_file).unwrap();
}

fn check_clangd_cpp(session: &mut Session, root: &Path) {
    let cpp_file = root.join("engine.cpp");
    let cpp_src = "struct Counter {\n\
                   \x20   int total;\n\
                   \x20   int increment(int step) { return total + step; }\n\
                   };\n\
                   int run() {\n\
                   \x20   Counter c{0};\n\
                   \x20   return c.inc";
    std::fs::write(&cpp_file, cpp_src).unwrap();
    session.server().open(&cpp_file, "cpp", cpp_src).unwrap();
    let comp_pos = position_of(cpp_src, cpp_src.chars().count());
    let (item, _) = until("clangd C++ completion", || {
        let srv = session.server();
        let list =
            answer(|tx| srv.completion(&cpp_file, comp_pos, None, move |r| drop(tx.send(r))))?
                .ok()?;
        list.items
            .into_iter()
            .find(|i| i.label.contains("increment"))
    });
    assert!(item.label.contains("increment"));
    session.server().close(&cpp_file).unwrap();
}

#[test]
#[ignore = "needs pylsp; run with --ignored"]
fn python_pylsp() {
    let Some(pylsp) = installed(
        &[
            PathBuf::from("/opt/homebrew/anaconda3/bin/pylsp"),
            home().join(".local/bin/pylsp"),
            PathBuf::from("/opt/homebrew/bin/pylsp"),
        ],
        "pylsp",
    ) else {
        return;
    };
    let base = base();
    let project = tempfile::Builder::new()
        .prefix("pylsp-")
        .tempdir_in(&base)
        .unwrap();
    let root = project.path().to_path_buf();
    let mut session = Session::start(&pylsp, &[], &root, base.join("pylsp"));
    let py_file = root.join("app.py");
    let py_src = "def compute_total(price: int, tax: int) -> int:\n\
                  \x20   \"\"\"Computes total with tax.\"\"\"\n\
                  \x20   return price + tax\n\n\
                  result = compute_total(10, 2)\n";
    std::fs::write(&py_file, py_src).unwrap();
    session.server().open(&py_file, "python", py_src).unwrap();

    let hover_pos = position_of(py_src, index_of(py_src, "compute_total(10", 3));
    let (hover, _) = until("pylsp hover", || {
        let srv = session.server();
        answer(|tx| srv.hover(&py_file, hover_pos, move |r| drop(tx.send(r))))
            .and_then(|r| r.ok().flatten())
            .filter(|h| h.markdown.contains("compute_total"))
    });
    assert!(hover.markdown.contains("tax"), "{}", hover.markdown);

    let def_pos = position_of(py_src, index_of(py_src, "compute_total(10", 2));
    let (loc, _) = until("pylsp definition", || {
        session
            .server()
            .definition(&py_file, def_pos.line + 1, def_pos.character + 1)
            .ok()
            .flatten()
    });
    assert_eq!(loc.line, 1);

    let comp_src = format!("{py_src}\nval = compute_to");
    session.server().change(&py_file, &comp_src).unwrap();
    let comp_pos = position_of(&comp_src, comp_src.chars().count());
    let (item, _) = until("pylsp completion", || {
        let srv = session.server();
        let list =
            answer(|tx| srv.completion(&py_file, comp_pos, None, move |r| drop(tx.send(r))))?
                .ok()?;
        list.items
            .into_iter()
            .find(|i| i.label.starts_with("compute_total"))
    });
    assert!(item.label.starts_with("compute_total"));
    session.server().close(&py_file).unwrap();
}

#[test]
#[ignore = "needs ruff; run with --ignored"]
fn python_ruff_quick_fix() {
    let Some(ruff) = installed(
        &[
            PathBuf::from("/Library/Frameworks/Python.framework/Versions/3.13/bin/ruff"),
            home().join(".local/bin/ruff"),
            PathBuf::from("/opt/homebrew/bin/ruff"),
        ],
        "ruff",
    ) else {
        return;
    };
    let base = base();
    let project = tempfile::Builder::new()
        .prefix("ruff-")
        .tempdir_in(&base)
        .unwrap();
    let root = project.path().to_path_buf();
    let mut session = Session::start(&ruff, &["server"], &root, base.join("ruff"));
    let py_file = root.join("lint_me.py");
    let py_src = "import os\n\nx = 1\n";
    std::fs::write(&py_file, py_src).unwrap();
    session.server().open(&py_file, "python", py_src).unwrap();
    let diags = diagnostics_until(&session.reports, &py_file, |d| {
        d.iter().any(|item| item.message.contains("os"))
    });
    assert!(!diags.is_empty());

    let range = Range {
        start: Position {
            line: 0,
            character: 0,
        },
        end: Position {
            line: 0,
            character: 9,
        },
    };
    let (actions, _) = until("ruff quick-fix codeAction", || {
        let srv = session.server();
        let list =
            answer(|tx| srv.code_actions(&py_file, range, move |r| drop(tx.send(r))))?.ok()?;
        (!list.is_empty()).then_some(list)
    });
    assert!(
        actions
            .iter()
            .any(|a| a.title.to_lowercase().contains("remove")),
        "{actions:#?}"
    );
    session.server().close(&py_file).unwrap();
}
