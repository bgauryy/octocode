//! `tiny-core`: the UI-free workspace, text buffer, grammar/tokenizer, symbol index, timeline,
//! notification center, codec, plugin host, `MCP` bridge, and `--headless` server core of `tinyeditor`.
//!
//! Contains zero GUI (`eframe` / `egui` / `winit` / `wry`) dependencies; `objc2` reaches it only through
//! `tiny-ocr`'s Apple Vision bindings, which run in the `--ocr-worker` child process.
#![forbid(unsafe_code)]

use std::ffi::OsString;

pub use {
    tiny_agent as agent, tiny_config as config, tiny_git as git, tiny_lsp as lsp,
    tiny_plugin as plugin, tiny_search as search, tiny_terminal as terminal,
};

pub mod bridge;
pub mod buffer;
pub mod codec;
pub mod crash;
pub mod debuggers;
mod debugger_catalog;
pub mod fs;
pub mod grammar;
pub mod headless;
pub mod lsp_offer;
pub mod notify;
pub mod plugin_host;
pub mod symbols;
pub mod timeline;
pub use grammar::vsix;

/// Reads `TINYEDITOR_<name>`, treating empty strings as unset.
pub fn app_env(name: &str) -> Option<OsString> {
    std::env::var_os(format!("TINYEDITOR_{name}")).filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs(&path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn six_core_layers_and_zero_gui_boundary_stay_strictly_enforced() {
        // L0: codec, notify, crash
        // L1: fs, buffer, grammar
        // L2: symbols, timeline, lsp_offer
        // L3: plugin_host
        // L4: bridge
        // L5: headless
        let rank: HashMap<&str, u8> = HashMap::from([
            ("codec", 0),
            ("notify", 0),
            ("crash", 0),
            ("fs", 1),
            ("buffer", 1),
            ("grammar", 1),
            ("symbols", 2),
            ("timeline", 2),
            ("lsp_offer", 2),
            ("plugin_host", 3),
            ("bridge", 4),
            ("headless", 5),
        ]);
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let src = manifest_dir.join("src");
        let mut files = Vec::new();
        collect_rs(&src, &mut files);

        let mut violations = Vec::new();
        for file in files {
            let Ok(rel) = file.strip_prefix(&src) else {
                continue;
            };
            let Some(first) = rel.components().next().and_then(|c| c.as_os_str().to_str()) else {
                continue;
            };
            let top = first.strip_suffix(".rs").unwrap_or(first);
            let Some(&from_rank) = rank.get(top) else {
                continue;
            };
            if rel
                .components()
                .any(|c| c.as_os_str() == "tests" || c.as_os_str() == "tests.rs")
            {
                continue;
            }
            let raw = std::fs::read_to_string(&file).expect("read source file");
            let prod = raw.split("#[cfg(test)]").next().unwrap_or("");
            for (line_idx, line) in prod.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                let mut rest = code;
                while let Some(pos) = rest.find("crate::") {
                    rest = &rest[pos + "crate::".len()..];
                    let target: String = rest
                        .chars()
                        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                        .collect();
                    if let Some(&to_rank) = rank.get(target.as_str())
                        && to_rank > from_rank
                    {
                        violations.push(format!(
                            "{}:{} ({top} L{from_rank} -> {target} L{to_rank})",
                            rel.display(),
                            line_idx + 1
                        ));
                    }
                }
            }
        }
        assert!(
            violations.is_empty(),
            "upward layer imports in tiny-core:\n{}",
            violations.join("\n")
        );
    }

    #[test]
    fn zero_gui_and_unsafe_boundaries_stay_enforced() {
        let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for ui_free in ["tiny-core", "tiny-terminal"] {
            let toml_val: toml::Value = toml::from_str(
                &std::fs::read_to_string(crates_dir.join(ui_free).join("Cargo.toml")).unwrap(),
            )
            .unwrap();
            let deps = toml_val["dependencies"].as_table().unwrap();
            for gui_crate in ["egui", "eframe", "winit", "wry", "objc2"] {
                assert!(
                    !deps.contains_key(gui_crate),
                    "{ui_free} must remain UI-free, found `{gui_crate}`"
                );
            }
        }

        let app_toml: toml::Value = toml::from_str(
            &std::fs::read_to_string(crates_dir.join("tiny-app/Cargo.toml")).unwrap(),
        )
        .unwrap();
        let app_deps = app_toml["dependencies"].as_table().unwrap();
        for leaf in [
            "tiny-config",
            "tiny-git",
            "tiny-search",
            "tiny-lsp",
            "tiny-plugin",
            "tiny-terminal",
            "tiny-agent",
            "alacritty_terminal",
        ] {
            assert!(
                !app_deps.contains_key(leaf),
                "tiny-app must depend on `{leaf}` exclusively through `tiny-core`"
            );
        }
        assert!(app_deps.contains_key("tiny-core"));
        assert!(app_deps.contains_key("tiny-ui"));

        let ui_toml: toml::Value = toml::from_str(
            &std::fs::read_to_string(crates_dir.join("tiny-ui/Cargo.toml")).unwrap(),
        )
        .unwrap();
        let ui_deps = ui_toml["dependencies"].as_table().unwrap();
        let ui_dep_keys: Vec<&str> = ui_deps.keys().map(String::as_str).collect();
        assert_eq!(
            ui_dep_keys,
            vec!["egui"],
            "tiny-ui must depend only on `egui` (no eframe and no tiny-* crates)"
        );

        for crate_name in [
            "tiny-config",
            "tiny-git",
            "tiny-search",
            "tiny-lsp",
            "tiny-plugin",
            "tiny-terminal",
            "tiny-agent",
            "tiny-core",
            "tiny-ui",
        ] {
            let root_src =
                std::fs::read_to_string(crates_dir.join(crate_name).join("src/lib.rs")).unwrap();
            assert!(
                root_src.contains("#![forbid(unsafe_code)]"),
                "{crate_name}/src/lib.rs must declare #![forbid(unsafe_code)]"
            );
        }
        // The one crate that calls OS frameworks denies `unsafe` and allows it only at
        // `#[expect(unsafe_code, reason = "...")]` sites with a SAFETY comment.
        let ocr = std::fs::read_to_string(crates_dir.join("tiny-ocr/src/lib.rs")).unwrap();
        assert!(ocr.contains("#![deny(unsafe_code)]"));
        for file in ["tiny-ocr/src/macos.rs", "tiny-ocr/src/winrt.rs"] {
            let src = std::fs::read_to_string(crates_dir.join(file)).unwrap();
            assert_eq!(
                src.matches("unsafe {").count(),
                src.matches("unsafe_code,").count(),
                "{file}: every `unsafe` block needs its own #[expect(unsafe_code, reason)]"
            );
            assert_eq!(
                src.matches("unsafe {").count(),
                src.matches("// SAFETY:").count(),
                "{file}: every `unsafe` block needs a SAFETY comment"
            );
        }
        let app_main = std::fs::read_to_string(crates_dir.join("tiny-app/src/main.rs")).unwrap();
        assert!(
            app_main.contains("#![deny(unsafe_code)]"),
            "tiny-app/src/main.rs must declare #![deny(unsafe_code)]"
        );
    }
}
