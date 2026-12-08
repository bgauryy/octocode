use std::collections::{HashMap, HashSet};
use std::time::Instant;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::*;
use crate::catalog::{Catalog, ServerEntry};
use crate::process::join_paths;
use crate::test_dir::TestDir;

#[cfg(unix)]
fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn catalog(detect: &str) -> Catalog {
    Catalog::parse(&format!(
        r#"
[[language]]
name = "x"
extensions = ["x"]
[[server]]
name = "xls"
languages = ["x"]
command = "xls --stdio"
runtime = "node"
[[server.install]]
kind = "npm"
package = "xls"
[[server.install]]
kind = "bundled"
detect = [{detect}]
provider = "the x toolchain"
"#
    ))
    .unwrap()
}

#[cfg(unix)]
#[test]
fn a_server_is_found_in_the_documented_order() {
    let dir = TestDir::new("find-order");
    let root = dir.path();
    let (servers, bin, tools, project) = (
        root.join("servers"),
        root.join("bin"),
        root.join("tools"),
        root.join("project"),
    );
    let toolchain_copy = root.join("toolchain/xls");
    script(
        &tools.join("detect-x"),
        &format!("echo {}", toolchain_copy.display()),
    );
    let catalog = catalog(&format!("\"{}\"", tools.join("detect-x").display()));
    let entry = catalog.server("xls").unwrap();
    let mut ctx = FindContext::new(servers.clone(), join_paths([bin.clone()]));
    ctx.project = Some(project.clone());

    // Nothing anywhere.
    assert_eq!(find_server(entry, &ctx), None);

    // The project's own copy only in a trusted folder.
    script(&project.join("node_modules/.bin/xls"), "");
    assert_eq!(find_server(entry, &ctx), None, "restricted folder");
    ctx.trusted = true;
    assert_eq!(find_server(entry, &ctx).unwrap().how, How::Project);

    // A toolchain's copy beats the project.
    script(&toolchain_copy, "");
    let found = find_server(entry, &ctx).unwrap();
    assert_eq!(
        (found.how, found.path.clone()),
        (How::Toolchain, toolchain_copy.clone())
    );
    assert_eq!(found.args, ["--stdio"]);

    // PATH beats the toolchain.
    script(&bin.join("xls"), "");
    assert_eq!(find_server(entry, &ctx).unwrap().how, How::Path);

    // The server home beats PATH.
    let installed = entry.home_in(&servers).join("node_modules/.bin/xls");
    script(&installed, "");
    let found = find_server(entry, &ctx).unwrap();
    assert_eq!((found.how, found.path), (How::ServerHome, installed));

    // The user's command beats everything, and a missing one is not replaced.
    script(&bin.join("my-xls"), "");
    ctx.configured = Some("my-xls --flag".to_owned());
    let found = find_server(entry, &ctx).unwrap();
    assert_eq!(
        (found.how, found.command_line()),
        (
            How::Configured,
            format!("{} --flag", bin.join("my-xls").display())
        )
    );
    ctx.configured = Some("missing-xls".to_owned());
    assert_eq!(find_server(entry, &ctx), None);
}

#[cfg(unix)]
#[test]
fn a_rustup_proxy_on_path_is_not_the_server() {
    let dir = TestDir::new("rustup-proxy");
    let bin = dir.path().join("bin");
    script(&bin.join("rustup"), "exit 1");
    std::os::unix::fs::symlink(bin.join("rustup"), bin.join("xls")).unwrap();
    let catalog = catalog("\"rustup\", \"which\", \"xls\"");
    let ctx = FindContext::new(dir.path().join("servers"), join_paths([bin]));
    assert_eq!(find_server(catalog.server("xls").unwrap(), &ctx), None);
}

#[cfg(unix)]
#[test]
fn a_detection_that_hangs_is_bounded() {
    let dir = TestDir::new("detect-bound");
    let slow = dir.path().join("slow");
    script(&slow, "sleep 30");
    let catalog = catalog(&format!("\"{}\"", slow.display()));
    let mut ctx = FindContext::new(dir.path().join("servers"), OsString::new());
    ctx.detect_timeout = Duration::from_millis(200);
    let started = Instant::now();
    assert_eq!(find_server(catalog.server("xls").unwrap(), &ctx), None);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn languages_rank_by_files_and_manifests() {
    let catalog = Catalog::embedded();
    let mut files: Vec<PathBuf> = (0..6)
        .map(|i| PathBuf::from(format!("src/f{i}.rs")))
        .collect();
    files.extend((0..3).map(|i| PathBuf::from(format!("web/f{i}.ts"))));
    files.extend([
        PathBuf::from("web/x.js"),
        PathBuf::from("tools/y.py"),
        PathBuf::from("Cargo.toml"),
        PathBuf::from("README"),
    ]);
    let manifests = [PathBuf::from("web/package.json"), PathBuf::from("pom.xml")];
    let ranked = project_languages(
        catalog,
        files.iter().map(PathBuf::as_path),
        manifests.iter().map(PathBuf::as_path),
    );
    let names: Vec<&str> = ranked.iter().map(|share| share.language.as_str()).collect();
    // Cargo.toml is also a toml file; the manifest-named language wins a tie.
    assert_eq!(names[..3], ["rust", "typescript", "javascript"]);
    let total: usize = ranked.iter().map(|share| share.files).sum();
    assert_eq!(
        total, 12,
        "every file of a catalog language, README excluded"
    );
    let rust = &ranked[0];
    assert_eq!(rust.manifests, ["Cargo.toml"]);
    assert!((rust.share - 6.0 / 12.0).abs() < 1e-9);
    let python = ranked
        .iter()
        .find(|share| share.language == "python")
        .unwrap();
    assert!(
        !python.qualifies(0.10) && python.qualifies(0.05),
        "the caller owns the threshold"
    );
    let javascript = ranked
        .iter()
        .find(|share| share.language == "javascript")
        .unwrap();
    assert!(
        javascript.qualifies(0.5),
        "package.json lifts a small language"
    );
    let kotlin = ranked
        .iter()
        .find(|share| share.language == "kotlin")
        .unwrap();
    assert!(
        kotlin.files == 0 && !kotlin.qualifies(0.0),
        "a manifest alone never qualifies"
    );
}

struct FakeFinder {
    found: HashMap<&'static str, Found>,
    tools: HashSet<&'static str>,
}

impl Finder for FakeFinder {
    fn find(&self, entry: &ServerEntry) -> Option<Found> {
        self.found.get(entry.name.as_str()).cloned()
    }
    fn has_tool(&self, tool: &str) -> bool {
        self.tools.contains(tool)
    }
    fn platform(&self) -> &'static str {
        "darwin-arm64"
    }
}

fn share(language: &str) -> LanguageShare {
    LanguageShare {
        language: language.to_owned(),
        files: 1,
        share: 1.0,
        manifests: Vec::new(),
    }
}

#[test]
fn offers_use_install_or_name_the_missing_tools() {
    let catalog = Catalog::embedded();
    let ra = Found {
        path: PathBuf::from("/r/rust-analyzer"),
        args: Vec::new(),
        env: Vec::new(),
        how: How::Toolchain,
    };
    let finder = FakeFinder {
        found: HashMap::from([("rust-analyzer", ra.clone())]),
        tools: HashSet::from(["npm"]),
    };
    let languages = [
        share("rust"),
        share("typescript"),
        share("javascript"),
        share("python"),
        share("vue"),
        share("swift"),
    ];
    let offers = plan_offer(&languages, catalog, &finder, |_| false);
    let summary: Vec<(Vec<String>, &str, &str)> = offers
        .iter()
        .map(|offer| {
            let kind = match &offer.action {
                OfferAction::Use { .. } => "use",
                OfferAction::Install { .. } => "install",
                OfferAction::NeedTool { .. } => "need",
            };
            (offer.languages.clone(), offer.server().name.as_str(), kind)
        })
        .collect();
    assert_eq!(
        summary,
        [
            (vec!["rust".to_owned()], "rust-analyzer", "use"),
            (
                vec!["typescript".to_owned(), "javascript".to_owned()],
                "typescript-language-server",
                "install"
            ),
            (vec!["python".to_owned()], "basedpyright", "install"),
            (vec!["swift".to_owned()], "sourcekit-lsp", "need"),
        ],
        "vue has no server offered alone"
    );
    let OfferAction::Use { found, .. } = &offers[0].action else {
        unreachable!()
    };
    assert_eq!(*found, ra);
    // basedpyright through npm only: uv is missing.
    let OfferAction::Install { recipes, .. } = &offers[2].action else {
        unreachable!()
    };
    assert_eq!(
        recipes
            .iter()
            .map(|recipe| recipe.kind())
            .collect::<Vec<_>>(),
        ["npm"]
    );
    let OfferAction::NeedTool { tools, .. } = &offers[3].action else {
        unreachable!()
    };
    assert_eq!(tools, &["Xcode or a Swift toolchain".to_owned()]);
    assert_eq!(offers[1].keys.len(), 8);
}

#[test]
fn without_their_tools_offers_fall_back_or_name_what_is_missing() {
    let catalog = Catalog::embedded();
    // Without npm or uv, Python falls to a server whose release can be fetched.
    let finder = FakeFinder {
        found: HashMap::new(),
        tools: HashSet::from(["curl", "tar"]),
    };
    let offers = plan_offer(&[share("python")], catalog, &finder, |_| false);
    assert_eq!(offers[0].server().name, "ty");
    // Nothing usable at all: the preferred server's missing tools.
    let none = FakeFinder {
        found: HashMap::new(),
        tools: HashSet::new(),
    };
    let offers = plan_offer(&[share("python"), share("go")], catalog, &none, |_| false);
    assert_eq!(
        offers
            .iter()
            .map(|offer| offer.action.clone())
            .collect::<Vec<_>>(),
        [
            OfferAction::NeedTool {
                server: catalog.server("basedpyright").unwrap(),
                tools: vec!["uv".into(), "npm".into()]
            },
            OfferAction::NeedTool {
                server: catalog.server("gopls").unwrap(),
                tools: vec!["go".into()]
            },
        ]
    );
    // A configured key gets no offer; the per-file offer plans one language.
    assert!(plan_offer(&[share("rust")], catalog, &finder, |key| key == "rs").is_empty());
    let offer = offer_for_file(Path::new("a/b.py"), catalog, &finder, |_| false).unwrap();
    assert_eq!(
        (offer.server().name.as_str(), offer.keys.clone()),
        ("ty", vec!["py".to_owned(), "pyi".to_owned()])
    );
    // A server the user picks is planned alone, even when it is not the preferred one.
    let pylsp = catalog.server("pylsp").unwrap();
    assert!(matches!(
        action_for_server(pylsp, &finder),
        OfferAction::NeedTool { tools, .. } if tools == ["uv"]
    ));
}

#[test]
fn user_tool_dirs_orders_nvm_versions_semantically_newest_first() {
    let temp = tempfile::TempDir::new().unwrap();
    let home = temp.path();
    for ver in ["v9.11.2", "v22.23.2", "v20.20.0", "v26.13.0"] {
        std::fs::create_dir_all(home.join(".nvm/versions/node").join(ver).join("bin")).unwrap();
    }
    let dirs = user_tool_dirs(home);
    let nvm_bins: Vec<String> = dirs
        .iter()
        .filter_map(|p| {
            let ver = p.parent()?.file_name()?.to_str()?;
            p.to_string_lossy()
                .contains(".nvm/versions/node")
                .then(|| ver.to_owned())
        })
        .collect();
    assert_eq!(nvm_bins, ["v26.13.0", "v22.23.2", "v20.20.0", "v9.11.2"]);
}
