//! A file's offer, the plugins' servers, and settings over choices.

use super::*;

#[test]
fn a_file_offer_names_its_installer_and_its_never_key() {
    let mut offers = LspOffers::new(Path::new("/nowhere"), no_wake());
    let uv = server("basedpyright")
        .install
        .iter()
        .find(|r| r.kind() == "uv")
        .unwrap();
    offers.project_offer(Vec::new(), |_| false);
    let toast = offers
        .file_offer(
            offer(
                &["python"],
                &["py", "pyi"],
                OfferAction::Install {
                    server: server("basedpyright"),
                    recipes: vec![uv],
                },
            ),
            "py",
        )
        .expect("the project's plan is in and does not cover the key");
    assert_eq!(toast.key, "lsp.offer.python");
    assert_eq!(
        toast.title,
        "Install basedpyright, the Python language server?"
    );
    assert_eq!(toast.body.as_deref(), Some("It uses uv."));
    assert_eq!(toast.never_key.as_deref(), Some("lsp.never.py"));
    let brew = server("jdtls")
        .install
        .iter()
        .find(|r| r.kind() == "brew")
        .unwrap();
    offers.project_offer(Vec::new(), |_| false);
    let toast = offers
        .file_offer(
            offer(
                &["java"],
                &["java"],
                OfferAction::Install {
                    server: server("jdtls"),
                    recipes: vec![brew],
                },
            ),
            "java",
        )
        .expect("the project's plan is in and does not cover the key");
    assert!(toast.body.unwrap().contains("outside the editor's folder"));
    offers.project_offer(Vec::new(), |_| false);
    let toast = offers
        .file_offer(
            offer(
                &["c"],
                &["c"],
                OfferAction::NeedTool {
                    server: server("clangd"),
                    tools: vec!["curl".into(), "unzip".into()],
                },
            ),
            "c",
        )
        .expect("the project's plan is in and does not cover the key");
    assert_eq!(
        toast.body.as_deref(),
        Some("Install curl or unzip to get clangd.")
    );
}

#[test]
fn plugin_servers_join_the_catalog_offers_come_from() {
    let mut offers = LspOffers::new(Path::new("/nowhere"), no_wake());
    let gleam: toml::Table = toml::from_str(
        "name = \"gleam\"\nlanguages = [\"gleam\"]\ncommand = \"gleam lsp\"\nruntime = \"none\"\n[[install]]\nkind = \"brew\"\nformula = \"gleam\"\n",
    )
    .unwrap();
    let bad: toml::Table = toml::from_str("name = \"bad\"\nlanguages = [\"x\"]\n").unwrap();
    let servers = vec![("lang-gleam".to_owned(), gleam), ("broken".to_owned(), bad)];
    let problems = offers.set_plugin_servers(servers.clone());
    assert!(
        problems.len() == 1 && problems[0].starts_with("broken"),
        "{problems:?}"
    );
    let catalog = offers.catalog();
    assert_eq!(catalog.servers_for("gleam")[0].name, "gleam");
    assert!(offers.set_plugin_servers(servers).is_empty());
    assert!(
        Arc::ptr_eq(&offers.catalog(), &catalog),
        "a reload builds nothing"
    );
    let Effect::Choose { servers, .. } = &offers.clicked("k", "lsp.choose:gleam")[0] else {
        panic!()
    };
    assert_eq!(servers, &["gleam".to_owned()]);

    // A plan made from this catalog outlives it: it owns its server entry.
    let gleam = catalog.server("gleam").unwrap();
    offers.project_offer(Vec::new(), |_| false);
    let toast = offers
        .file_offer(
            offer(
                &["gleam"],
                &["gleam"],
                OfferAction::Use {
                    server: gleam,
                    found: found("/g/gleam"),
                },
            ),
            "gleam",
        )
        .expect("the project's plan is in and does not cover the key");
    let plugin_catalog = Arc::downgrade(&catalog);
    drop(catalog);
    offers.set_plugin_servers(Vec::new());
    assert!(
        plugin_catalog.upgrade().is_none(),
        "the replaced catalog is freed, not leaked"
    );
    assert!(offers.catalog().server("gleam").is_none());
    assert_eq!(
        offers.clicked(&toast.key, "lsp.use:gleam"),
        [Effect::Use {
            server: "gleam".into(),
            keys: vec!["gleam".into()],
            command: "/g/gleam".into()
        }]
    );
}

#[test]
fn settings_win_over_the_chosen_server() {
    let config = BTreeMap::from([("rs".to_owned(), "my-ra".to_owned())]);
    let chosen = |key: &str| (key == "rs" || key == "py").then(|| "picked".to_owned());
    assert_eq!(command_for(&config, chosen, "rs").as_deref(), Some("my-ra"));
    assert_eq!(
        command_for(&config, chosen, "py").as_deref(),
        Some("picked")
    );
    assert_eq!(command_for(&config, chosen, "go"), None);
    assert_eq!(
        file_key(Catalog::embedded(), Path::new("a/Dockerfile")).as_deref(),
        Some("dockerfile")
    );
}
