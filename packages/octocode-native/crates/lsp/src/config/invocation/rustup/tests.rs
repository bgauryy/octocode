//! rustup's answers kept on disk: a new process (here: the in-memory answer
//! forgotten) checks the stamps an earlier one kept instead of starting rustup,
//! and asks rustup again as soon as one of them differs.
#![cfg(unix)]

use super::{ANSWERS, Question, RustupView, selected_component_in};
use crate::test_support::TmpDir;
use octocode_engine::stamp::settle_written_so_far;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Answers `which rust-analyzer` with the content of `selected` beside it and
/// counts its runs.
const SCRIPT: &str = r#"#!/bin/sh
dir=$(dirname "$0")
echo run >> "$dir/../runs"
cat "$dir/selected"
"#;

struct Machine {
    root: TmpDir,
    proxy: PathBuf,
    workspace: PathBuf,
    view: RustupView,
    store: PathBuf,
}

fn executable(root: &TmpDir, relative: &str, content: &str) -> PathBuf {
    let path = root.write(relative, content);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

fn machine() -> Machine {
    let root = TmpDir::new();
    executable(&root, "cargo/bin/rustup", SCRIPT);
    let proxy = root.join("cargo/bin/rust-analyzer");
    std::os::unix::fs::symlink("rustup", &proxy).expect("proxy");
    let binary = executable(
        &root,
        "rustup-home/toolchains/stable/bin/rust-analyzer",
        "#!/bin/sh\n",
    );
    root.write("cargo/bin/selected", format!("{}\n", binary.display()));
    root.write(
        "rustup-home/settings.toml",
        "default_toolchain = \"stable\"\n",
    );
    let workspace = root.join("project");
    std::fs::create_dir_all(&workspace).expect("workspace");
    let view = RustupView {
        // The fake bin first, then the process's own: the script runs
        // system commands, as a real caller's `PATH` holds them.
        path_var: Some(
            std::env::join_paths(std::iter::once(root.join("cargo/bin")).chain(
                std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
            ))
            .expect("PATH"),
        ),
        home: Some(root.join("rustup-home")),
        toolchain: None,
    };
    let store = root.join("octocode-home/lsp/rustup-which.json");
    settle_written_so_far();
    Machine {
        root,
        proxy,
        workspace,
        view,
        store,
    }
}

impl Machine {
    fn runs(&self) -> usize {
        std::fs::read_to_string(self.root.join("cargo/runs")).map_or(0, |log| log.lines().count())
    }

    /// A new process's question: nothing kept in memory.
    fn ask_as_new_process(&self, store: Option<&Path>) -> Option<PathBuf> {
        ANSWERS.remove(&Question {
            proxy: self.proxy.clone(),
            workspace: self.workspace.clone(),
            home: self.view.home.clone(),
            toolchain: None,
        });
        selected_component_in(&self.view, &self.proxy, &self.workspace, store).expect("answered")
    }
}

#[test]
fn a_kept_answer_serves_the_next_process_without_rustup() {
    let machine = machine();
    let first = machine.ask_as_new_process(Some(&machine.store));
    assert!(first.is_some(), "the toolchain ships rust-analyzer");
    assert_eq!(machine.runs(), 1);
    for _ in 0..3 {
        assert_eq!(machine.ask_as_new_process(Some(&machine.store)), first);
    }
    assert_eq!(machine.runs(), 1, "later processes read the kept answer");
}

#[test]
fn without_a_store_each_process_asks_rustup() {
    let machine = machine();
    machine.ask_as_new_process(None);
    machine.ask_as_new_process(None);
    assert_eq!(machine.runs(), 2);
    assert!(!machine.store.exists(), "memory storage writes nothing");
}

#[test]
fn a_changed_input_asks_rustup_again() {
    let machine = machine();
    let first = machine.ask_as_new_process(Some(&machine.store));
    assert_eq!(machine.runs(), 1);
    machine.root.write(
        "rustup-home/settings.toml",
        "default_toolchain = \"nightly\"\n",
    );
    settle_written_so_far();
    assert_eq!(machine.ask_as_new_process(Some(&machine.store)), first);
    assert_eq!(machine.runs(), 2, "rustup's settings changed");
    assert_eq!(machine.ask_as_new_process(Some(&machine.store)), first);
    assert_eq!(machine.runs(), 2, "the new answer is kept");
}

#[test]
fn a_changed_binary_asks_rustup_again() {
    let machine = machine();
    let binary = machine
        .ask_as_new_process(Some(&machine.store))
        .expect("binary");
    std::fs::remove_file(&binary).expect("remove");
    executable(
        &machine.root,
        "rustup-home/toolchains/stable/bin/rust-analyzer",
        "#!/bin/sh\necho replaced\n",
    );
    settle_written_so_far();
    machine.ask_as_new_process(Some(&machine.store));
    assert_eq!(machine.runs(), 2);
}

#[test]
fn an_answer_whose_inputs_changed_is_dropped_from_the_file() {
    let machine = machine();
    machine.ask_as_new_process(Some(&machine.store));
    let other = machine.root.join("other");
    std::fs::create_dir_all(&other).expect("other workspace");
    // A new toolchain changes what every kept answer read.
    executable(
        &machine.root,
        "rustup-home/toolchains/nightly/bin/cargo",
        "#!/bin/sh\n",
    );
    settle_written_so_far();
    let other_machine = Machine {
        workspace: other,
        ..machine
    };
    other_machine.ask_as_new_process(Some(&other_machine.store));
    let kept = std::fs::read_to_string(&other_machine.store).expect("store");
    assert_eq!(
        kept.matches("\"proxy\"").count(),
        1,
        "only the answer that still holds is kept: {kept}"
    );
}
