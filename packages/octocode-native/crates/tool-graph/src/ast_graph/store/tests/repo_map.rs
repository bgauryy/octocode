//! `map`: every file ranked by PageRank of the production edges between
//! files, an import cycle ranked as one node, each row with why it ranks
//! (rank, fanIn, fanOut) and the declarations other files reference or it
//! exports; personalized by `target`, paged without loss.
use super::*;

/// The semantic fixture of the end-to-end checks: `core.js` is imported by
/// two files and reached through a re-export by a third; `cycle-a.js` and
/// `cycle-b.js` import only each other; `isolated.js` touches nothing.
fn sem() -> Fixture {
    let dir = git_app(&[
        (
            "core.js",
            "export function core(value) { return value + 1; }\nexport function unrelated() { return 0; }\nfunction hidden() { return 2; }\n",
        ),
        (
            "barrel.js",
            "export { core as publicCore } from './core.js';\n",
        ),
        (
            "service.js",
            "import { publicCore as compute } from './barrel.js';\nexport function service(value) { return compute(value); }\n",
        ),
        (
            "entry.js",
            "import { service } from './service.js';\nimport { core } from './core.js';\nexport function entry(value) { return service(value) + core(value); }\n",
        ),
        (
            "cycle-a.js",
            "import { cycleB } from './cycle-b.js';\nexport function cycleA(n) { return n > 0 ? cycleB(n - 1) : 0; }\n",
        ),
        (
            "cycle-b.js",
            "import { cycleA } from './cycle-a.js';\nexport function cycleB(n) { return n > 0 ? cycleA(n - 1) : 0; }\n",
        ),
        (
            "isolated.js",
            "export function disconnected(value) { return value; }\n",
        ),
    ]);
    assert_eq!(
        ingest_fixture(dir.0.as_path(), None).class,
        ExitClass::Success
    );
    dir
}

fn rows(out: &GraphOutput) -> Vec<Value> {
    out.value["rows"].as_array().cloned().unwrap_or_default()
}

fn paths(rows: &[Value]) -> Vec<String> {
    rows.iter()
        .map(|row| row["path"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// Every map row, page by page through `offset`, and the first page.
fn walk_map(root: &Path, limit: usize, tweak: impl Fn(&mut QueryOptions)) -> (Vec<Value>, Value) {
    let mut collected = Vec::new();
    let mut first = Value::Null;
    loop {
        let out = ask(root, "map", None, |o| {
            tweak(o);
            o.limit = Some(limit);
            o.offset = Some(collected.len());
        });
        assert_eq!(out.class, ExitClass::Success, "{}", out.value);
        if first.is_null() {
            first = out.value.clone();
        }
        let page = rows(&out);
        assert!(
            !page.is_empty(),
            "an empty page before the end: {}",
            out.value
        );
        collected.extend(page);
        if out.value["pagination"]["hasMore"] != true {
            return (collected, first);
        }
    }
}

/// `map` ranks around every target it is sent, one or several.
#[test]
fn map_ranks_around_several_targets() {
    let dir = sem();
    let root = dir.0.as_path();
    let every = rows(&ask(root, "map", None, |_| {}))
        .iter()
        .map(|row| row["path"].as_str().expect("a path").to_owned())
        .collect::<Vec<_>>();
    let mut targets = every[..2].to_vec();
    let out = ask(root, "map", None, |o| o.targets = targets.clone());
    assert_eq!(out.class, ExitClass::Success, "{}", out.value);
    let mut around = out.value["around"]
        .as_array()
        .expect("the targets it ranked around")
        .iter()
        .map(|path| path.as_str().expect("a path").to_owned())
        .collect::<Vec<_>>();
    around.sort();
    targets.sort();
    assert_eq!(around, targets, "{}", out.value);
}

/// The most depended-on file ranks first, a cycle nobody else imports does
/// not outrank it by passing rank to itself, and each row says why.
#[test]
fn map_ranks_the_most_depended_on_file_first() {
    let dir = sem();
    let root = dir.0.as_path();
    let out = ask(root, "map", None, |_| {});
    assert_eq!(out.class, ExitClass::Success, "{}", out.value);
    let listed = rows(&out);
    assert_eq!(listed[0]["path"], "app/core.js", "{}", out.value);
    let core = &listed[0];
    assert_eq!(core["fanIn"], 3, "{core}");
    assert_eq!(core["fanOut"], 0, "{core}");
    let ranks = listed
        .iter()
        .map(|row| row["rank"].as_f64().unwrap_or_else(|| panic!("{row}")))
        .collect::<Vec<_>>();
    assert!(ranks.windows(2).all(|w| w[0] >= w[1]), "{ranks:?}");
    let sum = ranks.iter().sum::<f64>();
    assert!((sum - 1.0).abs() < 1e-3, "ranks sum to {sum}");
    // Signatures, not bodies: what other files reference first, then what
    // the file exports; a private, unreferenced helper is no key.
    let declarations = core["declarations"]
        .as_array()
        .unwrap_or_else(|| panic!("{core}"));
    let names = declarations
        .iter()
        .map(|d| d["symbolName"].as_str().unwrap_or_default())
        .collect::<Vec<_>>();
    assert_eq!(names, ["core", "unrelated"], "{core}");
    assert_eq!(declarations[0]["params"], "(value)", "{core}");
    assert_eq!(declarations[0]["line"], 1, "{core}");
    assert_eq!(declarations[0]["refs"], 3, "{core}");
    assert!(declarations[1].get("refs").is_none(), "{core}");
    assert!(
        !out.value.to_string().contains("return value + 1"),
        "{}",
        out.value
    );
    // The cycle's members tie with the files nothing depends on.
    let rank_of = |path: &str| {
        listed
            .iter()
            .find(|row| row["path"] == path)
            .and_then(|row| row["rank"].as_f64())
            .unwrap_or_else(|| panic!("{path}: {}", out.value))
    };
    assert!(rank_of("app/cycle-a.js") < rank_of("app/barrel.js"));
    assert!(
        (rank_of("app/cycle-a.js") - rank_of("app/isolated.js")).abs() < 1e-9,
        "{}",
        out.value
    );
    // A map ranks one way, which its description states: no row repeats it.
    assert!(out.value.get("rankBy").is_none(), "{}", out.value);
}

/// Paging lists every file exactly once, in rank order, under one total.
#[test]
fn map_pages_list_every_file_once() {
    let dir = sem();
    let root = dir.0.as_path();
    let (whole, _) = walk_map(root, 100, |_| {});
    let (paged, first) = walk_map(root, 2, |_| {});
    assert_eq!(first["pagination"]["total"], 7, "{first}");
    assert_eq!(paths(&paged), paths(&whole));
    let mut unique = paths(&paged);
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 7, "{paged:?}");
}

/// `target` ranks around the files it names: they and what they use come
/// first, and a file they never reach ranks 0.
#[test]
fn map_ranks_around_a_target() {
    let dir = sem();
    let root = dir.0.as_path();
    let (listed, first) = walk_map(root, 100, |o| {
        o.target = Some("app/service.js".into());
    });
    let order = paths(&listed);
    assert_eq!(order[0], "app/service.js", "{listed:?}");
    let mut near = order[..3].to_vec();
    near.sort();
    assert_eq!(
        near,
        ["app/barrel.js", "app/core.js", "app/service.js"],
        "{listed:?}"
    );
    let rank_of = |path: &str| {
        listed
            .iter()
            .find(|row| row["path"] == path)
            .and_then(|row| row["rank"].as_f64())
            .unwrap_or_else(|| panic!("{path}: {listed:?}"))
    };
    assert_eq!(rank_of("app/entry.js"), 0.0, "{listed:?}");
    assert_eq!(rank_of("app/cycle-a.js"), 0.0, "{listed:?}");
    assert_eq!(first["around"], json!(["app/service.js"]), "{first}");
}
