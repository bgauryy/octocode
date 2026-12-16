//! How each edge a query returns was resolved: every name-bound edge
//! (calls, uses, inherits, passes) states its `confidence`, the `confidence`
//! floor drops the ones below it whatever their kind, a row states its
//! connection's strongest binding, and `impact` follows only the bindings at
//! or above its floor.
use super::*;

/// `b.js` extends and calls names it never imports from `a.js` (a
/// same-directory name match: a guess); `run` then calls `helperThing` again
/// through its import binding on a later line. `d.js` reaches `c.js` only by
/// such a guess, and `e.js` imports `d.js`.
fn guesses() -> Fixture {
    let dir = git_app(&[
        (
            "a.js",
            "export function helperThing(x) { return x; }\nexport class BaseShape {}\n",
        ),
        (
            "b.js",
            "import { helperThing as h } from './a.js';\nexport function run() {\n  const first = helperThing(1);\n  return first + h(2);\n}\nexport class Square extends BaseShape {}\n",
        ),
        ("c.js", "export function helperThing2() { return 1; }\n"),
        (
            "d.js",
            "export function caller2() { return helperThing2(); }\n",
        ),
        (
            "e.js",
            "import { caller2 } from './d.js';\nexport function top() { return caller2(); }\n",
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

fn row_to<'a>(rows: &'a [Value], id: &str) -> Option<&'a Value> {
    rows.iter().find(|row| row["id"] == id)
}

/// An inheritance found by a same-directory name, not a binding, is a guess:
/// its row says so, and the default floor (`high`) drops it as it drops a
/// guessed call.
#[test]
fn a_guessed_inheritance_states_its_confidence_and_stays_below_high() {
    let dir = guesses();
    let root = dir.0.as_path();
    let base = "app/a.js#BaseShape";
    let strict = ask(root, "walk", Some("app/b.js"), |_| {});
    assert!(
        rows(&strict).iter().all(|row| row["edge"] != "inherits"),
        "a guessed edge passed the high floor: {}",
        strict.value
    );
    let loose = ask(root, "walk", Some("app/b.js"), |o| {
        o.confidence = Some("medium".into());
    });
    let listed = rows(&loose);
    let inherited = row_to(&listed, base).unwrap_or_else(|| panic!("{}", loose.value));
    assert_eq!(inherited["edge"], "inherits", "{inherited}");
    assert_eq!(inherited["confidence"], "medium", "{inherited}");
    assert_eq!(inherited["via"], "extends:same-package", "{inherited}");
    // A bound edge of another kind states its confidence too.
    let uses = listed
        .iter()
        .find(|row| row["edge"] == "uses")
        .unwrap_or_else(|| panic!("{}", loose.value));
    assert_eq!(uses["confidence"], "high", "{uses}");
    // Witnesses count what the floor left out, of every bound kind.
    let witnesses = ask(root, "witnesses", Some("app/b.js"), |o| {
        o.edges = vec!["inherits".into()];
    });
    assert_eq!(
        witnesses.value["filteredByConfidence"], 1,
        "{}",
        witnesses.value
    );
}

/// Two edges join `run` to `helperThing`: a guess on line 3 and an import
/// binding on line 4. The row states the connection's strongest binding,
/// whichever line comes first, and counts both sites.
#[test]
fn a_row_states_its_connections_strongest_binding() {
    let dir = guesses();
    let root = dir.0.as_path();
    let out = ask(root, "callees", Some("app/b.js#run"), |o| {
        o.confidence = Some("low".into());
    });
    let listed = rows(&out);
    let target = row_to(&listed, "app/a.js#helperThing").unwrap_or_else(|| panic!("{}", out.value));
    assert_eq!(target["confidence"], "high", "{target}");
    assert_eq!(target["via"], "import", "{target}");
    assert_eq!(target["siteCount"], 2, "{target}");
}

/// `impact` follows every edge unless `confidence` sets a floor: at `high`
/// a change reached only through a guessed call affects nothing beyond its
/// own file, and the tests it would run shrink with it.
#[test]
fn impact_confidence_high_follows_bound_edges_only() {
    let dir = guesses();
    let root = dir.0.as_path();
    let target = "app/c.js#helperThing2";
    let every = impacted(&ask(root, "impact", Some(target), |_| {}));
    let ids = |rows: &[(String, u64)]| rows.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
    assert!(
        ids(&every).contains(&"app/d.js".to_owned())
            && ids(&every).contains(&"app/e.js".to_owned()),
        "{every:?}"
    );
    let bound = ask(root, "impact", Some(target), |o| {
        o.confidence = Some("high".into());
    });
    let listed = ids(&impacted(&bound));
    assert!(
        !listed.contains(&"app/d.js".to_owned()) && !listed.contains(&"app/e.js".to_owned()),
        "{}",
        bound.value
    );
    // Every row at a floor states a confidence at or above it.
    let medium = ask(root, "impact", Some(target), |o| {
        o.confidence = Some("medium".into());
    });
    assert!(
        rows(&medium)
            .iter()
            .all(|row| matches!(row["confidence"].as_str(), Some("high" | "medium"))),
        "{}",
        medium.value
    );
    assert_eq!(ids(&impacted(&medium)), ids(&every), "{}", medium.value);
}
