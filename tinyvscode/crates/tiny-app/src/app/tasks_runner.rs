//! Integrated Tasks (`tasks.json` + `config.toml` `[tasks]` + auto-detected CLI hooks)
//! and Native Test Runner (`Testing: Run Tests`, `Cmd/Ctrl+Shift+T`).
//! Replaces GUI wrapper extensions for Cargo, pytest, Ruff, Biome, `ESLint`, npm/yarn/pnpm and Go.

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskEntry {
    pub name: String,
    pub command: String,
    pub source: &'static str,
    pub is_test: bool,
}

/// Collects all runnable workspace tasks in priority order:
/// 1. `config.toml` `[tasks]`
/// 2. `.vscode/tasks.json` (JSONC comments and trailing commas supported natively)
/// 3. Auto-detected stack CLI tasks (`Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod`)
pub fn discover_tasks(root: &Path, configured: &BTreeMap<String, String>) -> Vec<TaskEntry> {
    let mut out: Vec<TaskEntry> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for (name, cmd) in configured {
        if seen.insert(name.clone()) {
            let lower = name.to_ascii_lowercase();
            out.push(TaskEntry {
                name: name.clone(),
                command: cmd.clone(),
                source: "config.toml",
                is_test: lower.contains("test"),
            });
        }
    }

    for entry in parse_vscode_tasks_json(&root.join(".vscode/tasks.json")) {
        if seen.insert(entry.name.clone()) {
            out.push(entry);
        }
    }

    for entry in detect_native_cli_tasks(root) {
        if seen.insert(entry.name.clone()) {
            out.push(entry);
        }
    }
    out
}

/// Parses `.vscode/tasks.json` (`version: "2.0.0"`) using `tiny_config::strip_jsonc`.
pub fn parse_vscode_tasks_json(path: &Path) -> Vec<TaskEntry> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let clean = tiny_config::strip_jsonc(&raw);
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&clean) else {
        return Vec::new();
    };
    let Some(tasks) = json.get("tasks").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in tasks {
        let Some(cmd_base) = item.get("command").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let label = item
            .get("label")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(cmd_base)
            .trim();
        if label.is_empty() {
            continue;
        }
        let mut full_cmd = cmd_base.trim().to_owned();
        if let Some(args) = item.get("args").and_then(serde_json::Value::as_array) {
            for arg in args.iter().filter_map(serde_json::Value::as_str) {
                full_cmd.push(' ');
                if arg.contains(' ') {
                    full_cmd.push('\'');
                    full_cmd.push_str(&arg.replace('\'', "'\\''"));
                    full_cmd.push('\'');
                } else {
                    full_cmd.push_str(arg);
                }
            }
        }
        let group_str = match item.get("group") {
            Some(serde_json::Value::String(s)) => s.as_str(),
            Some(serde_json::Value::Object(obj)) => obj
                .get("kind")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(""),
            _ => "",
        };
        let is_test =
            group_str.eq_ignore_ascii_case("test") || label.to_ascii_lowercase().contains("test");
        out.push(TaskEntry {
            name: label.to_owned(),
            command: full_cmd,
            source: "tasks.json",
            is_test,
        });
    }
    out
}

fn detect_native_cli_tasks(root: &Path) -> Vec<TaskEntry> {
    let mut out = Vec::new();
    if root.join("Cargo.toml").is_file() {
        out.push(TaskEntry {
            name: "cargo: test".into(),
            command: "cargo test --workspace".into(),
            source: "Cargo.toml",
            is_test: true,
        });
        out.push(TaskEntry {
            name: "cargo: check".into(),
            command: "cargo check --workspace".into(),
            source: "Cargo.toml",
            is_test: false,
        });
        out.push(TaskEntry {
            name: "cargo: clippy".into(),
            command: "cargo clippy --workspace --all-targets -- -D warnings".into(),
            source: "Cargo.toml",
            is_test: false,
        });
    }
    if let Ok(pkg_raw) = std::fs::read_to_string(root.join("package.json"))
        && let Ok(pkg) = serde_json::from_str::<serde_json::Value>(&pkg_raw)
        && let Some(scripts) = pkg.get("scripts").and_then(serde_json::Value::as_object)
    {
        let runner = if root.join("pnpm-lock.yaml").is_file() {
            "pnpm"
        } else if root.join("yarn.lock").is_file() {
            "yarn"
        } else if root.join("bun.lockb").is_file() || root.join("bun.lock").is_file() {
            "bun run"
        } else {
            "npm run"
        };
        for key in scripts.keys() {
            out.push(TaskEntry {
                name: format!("npm: {key}"),
                command: format!("{runner} {key}"),
                source: "package.json",
                is_test: key.contains("test"),
            });
        }
    }
    if root.join("pyproject.toml").is_file() || root.join("pytest.ini").is_file() {
        out.push(TaskEntry {
            name: "python: pytest".into(),
            command: "pytest -q".into(),
            source: "pyproject.toml",
            is_test: true,
        });
        out.push(TaskEntry {
            name: "python: ruff check".into(),
            command: "ruff check .".into(),
            source: "pyproject.toml",
            is_test: false,
        });
    }
    if root.join("go.mod").is_file() {
        out.push(TaskEntry {
            name: "go: test".into(),
            command: "go test ./...".into(),
            source: "go.mod",
            is_test: true,
        });
        out.push(TaskEntry {
            name: "go: vet".into(),
            command: "go vet ./...".into(),
            source: "go.mod",
            is_test: false,
        });
    }
    out
}

/// Resolves the best native CLI test command for `active_file` (or the workspace's primary test task).
pub fn best_test_command(
    root: &Path,
    configured: &BTreeMap<String, String>,
    active_file: Option<&Path>,
) -> Option<(String, String)> {
    if let Some(file) = active_file {
        let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("");
        let rel = file.strip_prefix(root).unwrap_or(file);
        match ext {
            "py" if root.join("pyproject.toml").is_file() || root.join("pytest.ini").is_file() => {
                let rel_s = rel.to_string_lossy();
                return Some((format!("pytest {rel_s}"), format!("pytest -q '{rel_s}'")));
            }
            "go" if root.join("go.mod").is_file() => {
                let pkg_dir = rel.parent().map_or_else(
                    || "./...".to_owned(),
                    |p| {
                        let s = p.to_string_lossy();
                        if s.is_empty() {
                            ".".to_owned()
                        } else {
                            format!("./{s}")
                        }
                    },
                );
                return Some((format!("go test {pkg_dir}"), format!("go test {pkg_dir}")));
            }
            _ => {}
        }
    }
    discover_tasks(root, configured)
        .into_iter()
        .find(|t| t.is_test)
        .map(|t| (t.name, t.command))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vscode_tasks_jsonc_and_auto_detects_stack_test_runners() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".vscode")).unwrap();
        std::fs::write(
            root.join(".vscode/tasks.json"),
            r#"{
                // VS Code tasks with comments and trailing comma
                "version": "2.0.0",
                "tasks": [
                    {
                        "label": "Lint Biome",
                        "type": "shell",
                        "command": "npx",
                        "args": ["biome", "check", "."],
                    },
                ]
            }"#,
        )
        .unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();

        let tasks = discover_tasks(root, &BTreeMap::new());
        assert_eq!(tasks[0].name, "Lint Biome");
        assert_eq!(tasks[0].command, "npx biome check .");
        assert!(tasks.iter().any(|t| t.name == "cargo: test" && t.is_test));

        let (label, cmd) = best_test_command(root, &BTreeMap::new(), None).unwrap();
        assert_eq!(label, "cargo: test");
        assert_eq!(cmd, "cargo test --workspace");
    }
}
