//! Stack-specific profiles (`<base_home>/profiles/<name>`) and workspace-to-profile bindings.
//! Each profile isolates its own `config.toml` (`[lsp]`, `[tasks]`, `[plugins]`), `plugins/`
//! directory, and `Store` (`PLUGIN_GRANTS`), keeping unrelated language servers and plugins
//! completely unloaded.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::Store;

/// Recommended ceiling on enabled extensions in a single stack profile ("3-to-5 Extension Cap").
pub const RECOMMENDED_MAX_PLUGINS: usize = 5;

/// Default glob exclusions applied to workspace search, Quick Open, and file indexing even
/// when `.gitignore` is absent or incomplete.
pub const DEFAULT_EXCLUDE_GLOBS: &[&str] = &[
    "**/node_modules/**",
    "**/bower_components/**",
    "**/target/**",
    "**/venv/**",
    "**/.venv/**",
    "**/.next/**",
    "**/.nuxt/**",
    "**/.svelte-kit/**",
    "**/.turbo/**",
    "**/.parcel-cache/**",
    "**/.yarn/**",
    "**/.gradle/**",
    "**/dist/**",
    "**/coverage/**",
    "**/.cache/**",
    "**/.octocode/tmp/**",
    "**/__pycache__/**",
];

const PROFILE_CHOICE_PREFIX: &str = "workspace.profile:";

/// Validates a profile identifier (`1..=32` ASCII `[a-zA-Z0-9_-]` characters).
pub fn sanitize_profile_name(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty() || name.len() > 32 {
        bail!("profile name must be 1..=32 characters");
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        bail!("profile name may contain only ASCII letters, digits, '-' and '_'");
    }
    Ok(name.to_owned())
}

/// Resolves the effective `TINYEDITOR_HOME` directory for `profile` (`None` or `"default"` uses
/// `base_home` directly; named profiles live under `<base_home>/profiles/<name>`).
pub fn resolve_profile_home(base_home: &Path, profile: Option<&str>) -> Result<PathBuf> {
    match profile.map(str::trim).filter(|s| !s.is_empty()) {
        None | Some("default") => Ok(base_home.to_path_buf()),
        Some(other) => {
            let clean = sanitize_profile_name(other)?;
            Ok(base_home.join("profiles").join(clean))
        }
    }
}

/// Lists all available profiles under `base_home` (`"default"` first, then sorted named profiles).
pub fn list_profiles(base_home: &Path) -> Vec<String> {
    let mut out = vec!["default".to_owned()];
    let dir = base_home.join("profiles");
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n != "default" && sanitize_profile_name(n).is_ok())
            .collect();
        names.sort();
        names.dedup();
        out.extend(names);
    }
    out
}

/// Creates `<base_home>/profiles/<name>` with a lean stack-specific `config.toml` if absent.
pub fn create_profile(base_home: &Path, raw_name: &str) -> Result<PathBuf> {
    let name = sanitize_profile_name(raw_name)?;
    if name == "default" {
        crate::ensure_home(base_home)?;
        return Ok(base_home.to_path_buf());
    }
    let dir = base_home.join("profiles").join(&name);
    crate::ensure_home(&dir)?;
    let cfg_path = dir.join("config.toml");
    if !cfg_path.exists() {
        let template = stack_template(&name);
        std::fs::write(&cfg_path, template)
            .with_context(|| format!("could not write {}", cfg_path.display()))?;
    }
    Ok(dir)
}

fn stack_template(profile: &str) -> String {
    let lower = profile.to_ascii_lowercase();
    let (lsp_block, task_block) = if lower.contains("py") {
        (
            "py = \"pyright-langserver --stdio\"\n",
            "lint = \"ruff check .\"\nformat = \"ruff format --check .\"\ntest = \"pytest -q\"\n",
        )
    } else if lower.contains("rust") || lower == "rs" {
        (
            "rs = \"rust-analyzer\"\n",
            "check = \"cargo check --workspace\"\nlint = \"cargo clippy --workspace -- -D warnings\"\ntest = \"cargo test --workspace\"\n",
        )
    } else if lower.contains("ts") || lower.contains("web") || lower.contains("react") {
        (
            "ts = \"typescript-language-server --stdio\"\ntsx = \"typescript-language-server --stdio\"\n",
            "lint = \"npx biome check .\"\ntest = \"npm test\"\n",
        )
    } else if lower.contains("go") {
        (
            "go = \"gopls\"\n",
            "lint = \"go vet ./...\"\ntest = \"go test ./...\"\n",
        )
    } else {
        ("", "")
    };
    format!(
        "# Stack profile: {profile} (keep <= {RECOMMENDED_MAX_PLUGINS} active plugins)\n\
         bracket_colorization = true\n\
         bracket_guides = true\n\
         linked_editing = true\n\
         sticky_scroll = true\n\
         error_lens = true\n\
         error_lens_max_problems = 25\n\n\
         [lsp]\n{lsp_block}\n\
         [tasks]\n{task_block}"
    )
}

impl Store {
    pub fn workspace_profile(&self, storage_key: &str) -> Option<String> {
        self.choice(&format!("{PROFILE_CHOICE_PREFIX}{storage_key}"))
            .ok()
            .flatten()
    }

    pub fn set_workspace_profile(&self, storage_key: &str, profile: &str) -> Result<()> {
        let clean = sanitize_profile_name(profile)?;
        let full = format!("{PROFILE_CHOICE_PREFIX}{storage_key}");
        let val = (clean != "default").then_some(clean.as_str());
        self.set_choice(&full, val)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_profiles_and_workspace_binding_roundtrip() {
        let dir = tempfile::TempDir::new().unwrap();
        let base = dir.path();
        assert_eq!(list_profiles(base), vec!["default".to_owned()]);
        assert_eq!(resolve_profile_home(base, None).unwrap(), base);
        assert_eq!(resolve_profile_home(base, Some("default")).unwrap(), base);

        let py_dir = create_profile(base, "python").unwrap();
        let rs_dir = create_profile(base, "rust").unwrap();
        assert_eq!(py_dir, base.join("profiles/python"));
        assert_eq!(rs_dir, base.join("profiles/rust"));
        assert_eq!(list_profiles(base), vec!["default", "python", "rust"]);

        let py_cfg = std::fs::read_to_string(py_dir.join("config.toml")).unwrap();
        let (parsed, unknown) = crate::Config::parse(&py_cfg).unwrap();
        assert!(unknown.is_empty());
        assert!(parsed.lsp.contains_key("py"));
        assert!(!parsed.lsp.contains_key("rs"));

        let (store, _) = Store::open(base).unwrap();
        assert_eq!(store.workspace_profile("/repo/py"), None);
        store.set_workspace_profile("/repo/py", "python").unwrap();
        assert_eq!(
            store.workspace_profile("/repo/py").as_deref(),
            Some("python")
        );
        store.set_workspace_profile("/repo/py", "default").unwrap();
        assert_eq!(store.workspace_profile("/repo/py"), None);
    }
}
