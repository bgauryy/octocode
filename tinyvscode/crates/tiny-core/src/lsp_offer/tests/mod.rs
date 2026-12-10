//! Offers, clicks and installs, against the embedded catalog and fake installers.

mod install;
mod notices;

use std::time::{Duration, Instant};

use tiny_lsp::detect::{Found, How};

use super::*;

fn no_wake() -> Arc<dyn Fn() + Send + Sync> {
    Arc::new(|| {})
}

fn server(name: &str) -> &'static ServerEntry {
    Catalog::embedded().server(name).unwrap()
}

fn offer(languages: &[&str], keys: &[&str], action: OfferAction<'_>) -> Plan {
    Plan::from(Offer {
        languages: languages.iter().map(ToString::to_string).collect(),
        keys: keys.iter().map(ToString::to_string).collect(),
        action,
    })
}

fn found(path: &str) -> Found {
    Found {
        path: PathBuf::from(path),
        args: Vec::new(),
        env: Vec::new(),
        how: How::Path,
    }
}

fn npm(name: &str) -> &'static Recipe {
    server(name)
        .install
        .iter()
        .find(|r| r.kind() == "npm")
        .unwrap()
}

#[test]
fn a_file_offer_waits_for_the_project_plan_and_is_not_offered_twice() {
    let mut offers = LspOffers::new(Path::new("/nowhere"), no_wake());
    let rust = || {
        offer(
            &["rust"],
            &["rs"],
            OfferAction::Use {
                server: server("rust-analyzer"),
                found: found("/bin/rust-analyzer"),
            },
        )
    };
    let python = offer(
        &["python"],
        &["py"],
        OfferAction::Use {
            server: server("basedpyright"),
            found: found("/bin/basedpyright-langserver"),
        },
    );
    // Files opened before the project's plan arrives wait for it.
    assert_eq!(offers.file_offer(rust(), "rs"), None);
    assert_eq!(offers.file_offer(python, "py"), None);
    // The plan offers Rust: the file's Rust offer is dropped, its Python offer shows.
    assert!(offers.project_offer(vec![rust()], |_| false).is_some());
    let shown: Vec<String> = offers
        .deferred_offers()
        .into_iter()
        .map(|n| n.key)
        .collect();
    assert_eq!(shown, ["lsp.offer.python"]);
    // Nothing is offered twice afterwards, and nothing waits any more.
    assert_eq!(offers.file_offer(rust(), "rs"), None);
    assert!(offers.deferred_offers().is_empty());
}

#[test]
fn the_project_offer_groups_servers_and_maps_clicks() {
    let mut offers = LspOffers::new(Path::new("/nowhere"), no_wake());
    let plan = vec![
        offer(
            &["rust"],
            &["rs"],
            OfferAction::Use {
                server: server("rust-analyzer"),
                found: found("/r a/rust-analyzer"),
            },
        ),
        offer(
            &["typescript", "javascript"],
            &["ts", "js"],
            OfferAction::Install {
                server: server("typescript-language-server"),
                recipes: vec![npm("typescript-language-server")],
            },
        ),
        offer(
            &["csharp"],
            &["cs"],
            OfferAction::NeedTool {
                server: server("csharp-ls"),
                tools: vec!["dotnet".into()],
            },
        ),
        offer(
            &["go"],
            &["go"],
            OfferAction::NeedTool {
                server: server("gopls"),
                tools: vec!["go".into()],
            },
        ),
    ];
    let toast = offers.project_offer(plan, |key| key == "go").unwrap();
    assert_eq!(toast.key, PROJECT_OFFER_KEY);
    assert_eq!(
        toast.title, "This project uses Rust, TypeScript, JavaScript and C#",
        "go was turned off"
    );
    let body = toast.body.clone().unwrap();
    assert!(
        body.contains("rust-analyzer is installed.") && body.contains("needs dotnet"),
        "{body}"
    );
    let ids: Vec<&str> = toast.buttons.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "lsp.use:rust-analyzer",
            "lsp.install:typescript-language-server",
            "lsp.choose:rust",
            "lsp.choose:typescript",
            "lsp.choose:csharp",
            "lsp.later"
        ]
    );
    assert!(!offers.should_ask("rs") && offers.should_ask("py"));

    // Use: the found command, quoted, for the offer's keys.
    assert_eq!(
        offers.clicked(PROJECT_OFFER_KEY, "lsp.use:rust-analyzer"),
        [Effect::Use {
            server: "rust-analyzer".into(),
            keys: vec!["rs".into()],
            command: "'/r a/rust-analyzer'".into()
        }]
    );
    assert!(
        offers
            .clicked(PROJECT_OFFER_KEY, "lsp.use:rust-analyzer")
            .is_empty(),
        "used once"
    );
    let Effect::Choose { servers, keys, .. } =
        &offers.clicked(PROJECT_OFFER_KEY, "lsp.choose:typescript")[0]
    else {
        panic!()
    };
    assert_eq!(servers[0], "typescript-language-server");
    assert!(keys.contains(&"tsx".to_owned()));
    assert!(offers.clicked(PROJECT_OFFER_KEY, "lsp.later").is_empty());
    assert!(
        LspOffers::new(Path::new("/x"), no_wake())
            .project_offer(Vec::new(), |_| false)
            .is_none()
    );
}

#[test]
fn an_installed_server_is_used_without_an_offer_and_a_missing_one_is_offered() {
    let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/lsp-auto");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let gopls = bin.join(if cfg!(windows) { "gopls.exe" } else { "gopls" });
    std::fs::write(&gopls, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&gopls, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let ctx = FindContext::new(dir.path().join("servers"), bin.clone().into_os_string());
    let catalog = Catalog::embedded();

    let command = auto_command_for_file(catalog, &ctx, Path::new("main.go")).unwrap();
    assert!(command.contains("gopls"), "{command}");

    let files = [PathBuf::from("main.go"), PathBuf::from("lib.lua")];
    let plans = plan_project(catalog, &ctx, &files, |_| false);
    assert!(
        plans
            .iter()
            .all(|p| !matches!(p.action, PlanAction::Use { .. })),
        "an installed server needs no offer"
    );
    assert!(
        plans.iter().any(|p| p.languages.iter().any(|l| l == "lua")),
        "a language with no installed server is still offered: {plans:?}"
    );
}

#[test]
fn a_failed_start_names_what_the_catalog_says_the_server_needs() {
    let catalog = Catalog::embedded();
    let note = |command: &str| start_failure_note(catalog, command);
    let ts = note("/h/.npm-global/bin/typescript-language-server --stdio").unwrap();
    assert!(ts.contains("TypeScript 5"), "{ts}");
    let windows = note("'C:\\Users\\u\\AppData\\Roaming\\npm\\typescript-language-server.cmd' --stdio");
    assert_eq!(windows.as_deref(), Some(ts.as_str()), "the .cmd shim is the same server");
    let gem = note("env GEM_PATH=/h/gems /h/gems/bin/ruby-lsp").unwrap();
    assert!(gem.contains("Ruby"), "{gem}");
    assert_eq!(note("my-own-server --stdio"), None);
}
