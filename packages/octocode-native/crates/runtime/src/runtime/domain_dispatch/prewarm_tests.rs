use super::*;
use octocode_runtime_base::config::LspPrewarm;

/// Every local tool's row may name a project manifest (a structureSearch
/// listing, a search hit, a read): `targeted` and `all` warm its server,
/// `off` warms nothing. A named source file stays the read and search tools'
/// under `targeted`.
#[test]
fn manifests_warm_under_every_mode_but_off() {
    let row = serde_json::json!({});
    for tool in [
        ToolId::StructureSearch,
        ToolId::LocalSearch,
        ToolId::LocalFetch,
    ] {
        assert!(!warms_manifests(LspPrewarm::Off, tool), "{tool:?}");
        assert!(!warms_named_file(LspPrewarm::Off, tool, &row), "{tool:?}");
        assert!(warms_manifests(LspPrewarm::Targeted, tool), "{tool:?}");
        assert!(warms_manifests(LspPrewarm::All, tool), "{tool:?}");
    }
    // A listing names files; a code-shape row reads the one it names.
    for (operation, warms) in [
        ("tree", false),
        ("files", false),
        ("match", true),
        ("syntaxTree", true),
        ("symbols", true),
    ] {
        let row = serde_json::json!({"operation": operation});
        assert_eq!(
            warms_named_file(LspPrewarm::Targeted, ToolId::StructureSearch, &row),
            warms,
            "{operation}"
        );
    }
}

/// A workspace holding a TypeScript file whose server, a script that exits
/// at once, a home `lsp-servers.json` configures: every prewarm the runtime
/// admits for it is counted, whether or not the server then runs.
struct Session {
    _dir: tempfile::TempDir,
    home: std::path::PathBuf,
    cwd: std::path::PathBuf,
}

impl Session {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().canonicalize().expect("canonical");
        let (home, cwd) = (root.join("home"), root.join("work"));
        std::fs::create_dir_all(&home).expect("home");
        std::fs::create_dir_all(&cwd).expect("work");
        let server = root.join("exiting-server");
        octocode_io::atomic::write_atomic_mode(&server, b"#!/bin/sh\nexit 1\n", 0o700, false)
            .expect("server script");
        std::fs::write(
            home.join("lsp-servers.json"),
            serde_json::json!({"languageServers": {".ts": {
                "command": server, "args": [], "languageId": "typescript"
            }}})
            .to_string(),
        )
        .expect("server config");
        std::fs::write(cwd.join("package.json"), "{}\n").expect("manifest");
        std::fs::write(cwd.join("a.ts"), "export function target() {}\n").expect("source");
        Self {
            _dir: dir,
            home,
            cwd,
        }
    }

    fn runtime(&self, prewarm: &str) -> crate::runtime::ToolRuntime {
        self.runtime_for(prewarm, crate::runtime::HostLifetime::Serving)
    }

    /// [`Self::runtime`] for a host that lives `lifetime`.
    fn runtime_for(
        &self,
        prewarm: &str,
        lifetime: crate::runtime::HostLifetime,
    ) -> crate::runtime::ToolRuntime {
        use octocode_runtime_base::config::{ConfigInput, FileInput, RuntimeSurface};
        let env = std::collections::BTreeMap::from([
            (
                octocode_runtime_base::config::environment::OCTOCODE_HOME.to_owned(),
                self.home.to_string_lossy().into_owned(),
            ),
            ("OCTOCODE_ENABLE_LOCAL".to_owned(), "true".to_owned()),
            ("OCTOCODE_LSP_PREWARM".to_owned(), prewarm.to_owned()),
        ]);
        crate::runtime::ToolRuntime::build(
            ConfigInput {
                env,
                cwd: self.cwd.clone(),
                os_home: self.home.clone(),
                global_env: FileInput::Missing {
                    path: self.home.join(".env"),
                },
                project_env: FileInput::Missing {
                    path: self.cwd.join(".octocode/.env"),
                },
                config_file: FileInput::Missing {
                    path: self.home.join(".octocoderc"),
                },
                project_config_file: FileInput::Missing {
                    path: self.cwd.join(".octocode/.octocoderc"),
                },
                runtime_surface: RuntimeSurface::Mcp,
            },
            octocode_runtime_base::execution::RuntimeLimits::DEFAULT,
            None,
            lifetime,
        )
        .expect("runtime")
    }

    /// One call of `tool` with `row`, answered.
    async fn call(&self, runtime: &crate::runtime::ToolRuntime, tool: &str, row: Value) {
        let admission = runtime.admit(format!("{tool}-call")).expect("admitted");
        runtime
            .execute(
                admission,
                tool.to_owned(),
                serde_json::json!({ "queries": [row] }),
                crate::runtime::Channel::Mcp,
            )
            .await
            .expect("call");
    }

    /// The calls of a session that reads and searches the TypeScript file:
    /// a hit, a read, an outline and a listing naming its manifest.
    async fn search_and_read(&self, runtime: &crate::runtime::ToolRuntime) {
        let file = self.cwd.join("a.ts");
        let calls = [
            (
                "localSearch",
                serde_json::json!({"rgCommand": format!("rg -i target '{}'", self.cwd.display())}),
            ),
            ("localFetch", serde_json::json!({"path": file})),
            (
                "structureSearch",
                serde_json::json!({"operation": "symbols", "path": self.cwd}),
            ),
            (
                "structureSearch",
                serde_json::json!({"operation": "tree", "path": self.cwd}),
            ),
        ];
        for (tool, row) in calls {
            self.call(runtime, tool, row).await;
        }
    }

    /// An lspSearch call: a path that does not exist answers at once.
    async fn lsp_search(&self, runtime: &crate::runtime::ToolRuntime) {
        let missing = self.cwd.join("missing.ts");
        self.call(
            runtime,
            "lspSearch",
            serde_json::json!({"path": missing, "operation": "documentSymbols"}),
        )
        .await;
    }
}

fn admitted(runtime: &crate::runtime::ToolRuntime) -> usize {
    prewarm::admitted(runtime.lsp_execution_config())
}

/// A session that only searches and reads starts no language server, under
/// the default `targeted` prewarm: each start is a whole-project index the
/// agent may never ask for. Its first lspSearch call opens prewarm, and from
/// then on the file a search hit names warms its server.
#[tokio::test]
async fn a_search_only_session_starts_no_language_server() {
    let session = Session::new();
    let runtime = session.runtime("targeted");
    session.search_and_read(&runtime).await;
    session.search_and_read(&runtime).await;
    assert_eq!(admitted(&runtime), 0, "no lspSearch yet: no server start");
    session.lsp_search(&runtime).await;
    session.search_and_read(&runtime).await;
    assert!(
        admitted(&runtime) >= 1,
        "after the first lspSearch a hit warms its file's server"
    );
    runtime.close().await;
}

/// A runtime that ends with its call (a one-shot CLI run) starts no server in
/// the background, whatever the setting and whatever the call: one it started
/// would be stopped when the process exits, its index thrown away.
#[tokio::test]
async fn a_one_call_runtime_starts_no_language_server() {
    let session = Session::new();
    for prewarm in ["targeted", "all"] {
        let runtime = session.runtime_for(prewarm, crate::runtime::HostLifetime::OneCall);
        session.lsp_search(&runtime).await;
        session.search_and_read(&runtime).await;
        assert_eq!(admitted(&runtime), 0, "{prewarm}");
        runtime.close().await;
    }
}

/// `all` is the eager opt-in: a search hit warms its file's server before any
/// lspSearch call, in a session that serves calls from now on.
#[tokio::test]
async fn prewarm_all_warms_a_hit_before_any_lsp_search() {
    let session = Session::new();
    let runtime = session.runtime("all");
    session.search_and_read(&runtime).await;
    assert!(admitted(&runtime) >= 1);
    runtime.close().await;
}
