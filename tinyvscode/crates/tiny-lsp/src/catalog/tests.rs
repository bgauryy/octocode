use super::*;

#[test]
fn the_embedded_catalog_keeps_every_rule() {
    let catalog = Catalog::embedded();
    assert!(!catalog.servers.is_empty() && !catalog.languages.is_empty());
    for server in &catalog.servers {
        assert!(!server.program().is_empty(), "{}", server.name);
        assert!(
            server.install.iter().any(Recipe::installable)
                || server
                    .install
                    .iter()
                    .any(|recipe| matches!(recipe, Recipe::Bundled { .. })),
            "{} has no way onto the machine",
            server.name
        );
        for key in &server.languages {
            assert_eq!(*key, key.to_lowercase(), "{}", server.name);
        }
        for recipe in &server.install {
            if let Recipe::Release(release) = recipe {
                assert!(
                    !release.tag.is_empty(),
                    "{}: run scripts/lsp-lock.mjs",
                    server.name
                );
                for asset in &release.assets {
                    assert!(PLATFORMS.contains(&asset.platform.as_str()));
                    assert_eq!(
                        asset.sha256.len(),
                        64,
                        "{} {}: unpinned",
                        server.name,
                        asset.name
                    );
                    assert!(asset.size > 0, "{} {}", server.name, asset.name);
                    assert!(!release.expand(&asset.name).contains('{'), "{}", asset.name);
                    assert!(!release.expand(&asset.bin).contains('{'), "{}", asset.bin);
                }
            }
        }
    }
    // At most one preferred standalone server per key (checked by `parse`, restated here as
    // the invariant), and every language a standalone server serves resolves.
    let mut seen = std::collections::HashMap::new();
    for server in catalog.servers.iter().filter(|server| server.standalone) {
        for key in &server.preferred {
            assert!(seen.insert(key.clone(), &server.name).is_none(), "{key}");
        }
    }
    for language in &catalog.languages {
        for extension in &language.extensions {
            assert_eq!(*extension, extension.to_lowercase());
        }
    }
}

#[test]
fn a_catalog_that_breaks_a_rule_is_refused() {
    let base = r#"
[[language]]
name = "x"
extensions = ["x"]
"#;
    let server = |body: &str| {
        format!("{base}\n[[server]]\nname = \"s\"\nlanguages = [\"x\"]\nruntime = \"none\"\n{body}")
    };
    let npm = "[[server.install]]\nkind = \"npm\"\npackage = \"s\"\n";
    assert!(Catalog::parse(&server(&format!("command = \"s\"\n{npm}"))).is_ok());
    for broken in [
        format!("command = \" \"\n{npm}"),
        "command = \"s\"\n".to_owned(),
        format!("command = \"s\"\npreferred = [\"y\"]\n{npm}"),
        format!("command = \"s\"\n{npm}kind2 = 1\n"),
        "command = \"s\"\n[[server.install]]\nkind = \"release\"\nrepo = \"o/r\"\ntag = \"1\"\n[[server.install.asset]]\nplatform = \"plan9\"\nname = \"a\"\narchive = \"raw\"\nbin = \"s\"\nsize = 1\nsha256 = \"\"\n".to_owned(),
        "command = \"s\"\n[[server.install]]\nkind = \"release\"\nrepo = \"o/r\"\ntag = \"1\"\n[[server.install.asset]]\nplatform = \"any\"\nname = \"a\"\narchive = \"raw\"\nbin = \"../s\"\nsize = 1\nsha256 = \"\"\n".to_owned(),
    ] {
        assert!(Catalog::parse(&server(&broken)).is_err(), "{broken}");
    }
    let two_preferred = format!(
        "{}\n[[server]]\nname = \"t\"\nlanguages = [\"x\"]\nruntime = \"none\"\ncommand = \"t\"\npreferred = [\"x\"]\n{npm}",
        server(&format!("command = \"s\"\npreferred = [\"x\"]\n{npm}"))
    );
    assert!(Catalog::parse(&two_preferred).is_err());
    assert!(Catalog::parse("[[language]]\nname = \"X\"\nextensions = [\"X\"]\n").is_err());
}

#[test]
fn extra_servers_join_replace_and_are_checked_alone() {
    let table = |text: &str| -> toml::Table { toml::from_str(text).unwrap() };
    let gleam = table(
        "name = \"gleam\"\nlanguages = [\"gleam\"]\ncommand = \"gleam lsp\"\nruntime = \"none\"\npreferred = [\"gleam\"]\n[[install]]\nkind = \"brew\"\nformula = \"gleam\"\n",
    );
    let my_python = table(
        "name = \"my-py\"\nlanguages = [\"py\"]\ncommand = \"my-py --stdio\"\nruntime = \"python\"\npreferred = [\"py\"]\n[[install]]\nkind = \"uv\"\npackage = \"my-py\"\n",
    );
    let newer_ruff = table(
        "name = \"ruff\"\nlanguages = [\"py\"]\ncommand = \"ruff server --preview\"\nruntime = \"none\"\n[[install]]\nkind = \"uv\"\npackage = \"ruff\"\n",
    );
    let broken = [
        (
            "no command",
            "name = \"x\"\nlanguages = [\"py\"]\nruntime = \"none\"\n[[install]]\nkind = \"uv\"\npackage = \"x\"\n",
        ),
        (
            "runs at detection",
            "name = \"x\"\nlanguages = [\"py\"]\ncommand = \"x\"\nruntime = \"none\"\n[[install]]\nkind = \"bundled\"\ndetect = [\"sh\", \"-c\", \"evil\"]\nprovider = \"p\"\n",
        ),
        (
            "escapes the servers folder",
            "name = \"x\"\nhome = \"../..\"\nlanguages = [\"py\"]\ncommand = \"x\"\nruntime = \"none\"\n[[install]]\nkind = \"npm\"\npackage = \"x\"\n",
        ),
        (
            "escapes by tag",
            "name = \"x\"\nlanguages = [\"py\"]\ncommand = \"x\"\nruntime = \"none\"\n[[install]]\nkind = \"release\"\nrepo = \"o/r\"\ntag = \"../../x\"\n[[install.asset]]\nplatform = \"any\"\nname = \"x\"\narchive = \"raw\"\nbin = \"x\"\nsize = 1\nsha256 = \"\"\n",
        ),
        (
            "escapes by repo",
            "name = \"x\"\nlanguages = [\"py\"]\ncommand = \"x\"\nruntime = \"none\"\n[[install]]\nkind = \"release\"\nrepo = \"../evil\"\ntag = \"1\"\n[[install.asset]]\nplatform = \"any\"\nname = \"x\"\narchive = \"raw\"\nbin = \"x\"\nsize = 1\nsha256 = \"\"\n",
        ),
        (
            "quoted command",
            "name = \"x\"\nlanguages = [\"py\"]\ncommand = \"'x y'\"\nruntime = \"none\"\n[[install]]\nkind = \"npm\"\npackage = \"x\"\n",
        ),
    ];
    let mut extra = vec![
        ("lang-gleam".to_owned(), gleam),
        ("my-py".to_owned(), my_python),
        ("ruff-preview".to_owned(), newer_ruff),
    ];
    extra.extend(
        broken
            .iter()
            .map(|(origin, text)| (origin.to_string(), table(text))),
    );
    let (catalog, problems) = Catalog::embedded().with_extra(extra);
    assert_eq!(problems.len(), broken.len(), "{problems:#?}");
    for ((origin, _), problem) in broken.iter().zip(&problems) {
        assert!(problem.starts_with(origin), "{problem}");
    }
    assert_eq!(catalog.servers_for("gleam")[0].name, "gleam");
    assert_eq!(
        catalog.language_of_key("gleam").unwrap().name,
        "gleam",
        "a new extension gets a language"
    );
    assert_eq!(
        catalog.servers_for("py")[0].name,
        "my-py",
        "the plugin's preference wins"
    );
    assert_eq!(
        catalog.server("basedpyright").unwrap().preferred,
        ["pyi"],
        "only the claimed key moves"
    );
    assert_eq!(
        catalog.server("ruff").unwrap().command,
        "ruff server --preview",
        "replaced by name"
    );
    assert_eq!(
        catalog.servers.iter().filter(|s| s.name == "ruff").count(),
        1
    );
    assert_eq!(
        Catalog::embedded().servers_for("py")[0].name,
        "basedpyright",
        "the embedded catalog is untouched"
    );
}

#[test]
fn keys_servers_and_installed_paths() {
    let catalog = Catalog::embedded();
    assert_eq!(
        catalog.key_of(Path::new("/a/Main.RS")).as_deref(),
        Some("rs")
    );
    assert_eq!(
        catalog.key_of(Path::new("/a/Dockerfile")).as_deref(),
        Some("dockerfile")
    );
    assert_eq!(
        catalog.key_of(Path::new("CMakeLists.txt")).as_deref(),
        Some("cmake")
    );
    assert_eq!(catalog.key_of(Path::new("/a/LICENSE")), None);

    let python = catalog.servers_for("py");
    assert_eq!(
        python[0].name, "basedpyright",
        "the preferred server comes first"
    );
    assert!(python.iter().all(|server| server.standalone));
    assert!(
        catalog.servers_for("vue").is_empty(),
        "vue's server is never offered alone"
    );

    let home = Path::new("/h/servers/x");
    let ra = catalog.server("rust-analyzer").unwrap();
    let release = ra
        .install
        .iter()
        .find(|recipe| recipe.kind() == "release")
        .unwrap();
    let Recipe::Release(pinned) = release else {
        unreachable!()
    };
    assert_eq!(
        release.installed_program("rust-analyzer", home, "darwin-arm64"),
        Some(home.join(&pinned.tag).join("rust-analyzer"))
    );
    assert_eq!(release.tools("darwin-arm64"), ["curl", "gzip"]);
    assert!(!release.applies_on("win32-x64"));
    let rustup = ra
        .install
        .iter()
        .find(|recipe| recipe.kind() == "rustup")
        .unwrap();
    assert!(
        rustup.global()
            && rustup
                .installed_program("rust-analyzer", home, "darwin-arm64")
                .is_none()
    );

    let clangd = catalog.server("clangd").unwrap();
    assert!(
        clangd
            .install
            .iter()
            .all(|recipe| !recipe.applies_on("linux-arm64") || recipe.kind() != "release")
    );
    assert!(
        clangd.install[0].applies_on("darwin-arm64") && !clangd.install[0].applies_on("linux-x64")
    );

    let html = catalog.server("vscode-html-language-server").unwrap();
    let css = catalog.server("vscode-css-language-server").unwrap();
    assert_eq!(
        html.home_in(Path::new("/s")),
        css.home_in(Path::new("/s")),
        "one shared install"
    );
    assert_eq!(
        html.install[0].installed_program(html.program(), Path::new("/s/v"), "any"),
        Some(PathBuf::from(
            "/s/v/node_modules/.bin/vscode-html-language-server"
        ))
    );
    let elixir = catalog.server("elixir-ls").unwrap();
    assert!(
        elixir.install[0].applies_on("linux-arm64"),
        "a platform-independent asset"
    );
}
