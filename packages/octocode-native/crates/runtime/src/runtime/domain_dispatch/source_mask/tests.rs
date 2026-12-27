use super::*;
use octocode_runtime_base::policy::path::PathPolicyConfig;
use serde_json::json;

/// A value secret only by its context (the name assigned it): a
/// fragment judged alone keeps it, the whole-source judgment hides it.
/// Fake values only.
const SOURCE: &str = "pub fn secret_key() -> &'static str {\n    let password = \"q8Zr2Lm5Xv9Tn4Bw7Kp1Hs3D\";\n    password\n}\n";

/// Rows name their paths as `shown_paths` states them: from the
/// workspace inside it, else from the row's `root` (an allowed root
/// outside the workspace, a clone), never from `workspaceRoot`, which an
/// lspSearch row names as one more path under that `root`. Every file a
/// row cites is judged whole, wherever its tree lies.
#[test]
fn every_cited_file_is_judged_whatever_tree_its_row_names_it_from() {
    let dir = tempfile::tempdir().expect("tempdir");
    let base = dir.path().canonicalize().expect("canonical tempdir");
    let (work, other) = (base.join("work"), base.join("other"));
    for tree in [&work, &other] {
        std::fs::create_dir_all(tree.join("rs/src")).expect("mkdir");
        std::fs::write(tree.join("rs/src/lib.rs"), SOURCE).expect("write source");
    }
    let paths = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(work.clone()),
        additional_roots: vec![other.clone()],
        ..Default::default()
    })
    .expect("policy");
    let security = ContentSecurity::new();
    let outside = other.join("rs/src/lib.rs");
    let inside = work.join("rs/src/lib.rs");
    // (query, row data, the file its rows cite)
    let cases = [
        // structureSearch match over a directory of another allowed root.
        (
            json!({"operation":"match","path": other.join("rs")}),
            json!({"root": other, "matchCount": 1, "files":[{"path":"rs/src/lib.rs","matches":["2:\"q8Zr2Lm5Xv9Tn4Bw7Kp1Hs3D\" (in 0)"]}]}),
            &outside,
        ),
        // lspSearch: `workspaceRoot` is one more path under `root`.
        (
            json!({"operation":"references","path": other.join("rs/src/lib.rs"),"symbolName":"secret_key","line":1}),
            json!({"root": other, "workspaceRoot":"rs", "files":[{"path":"rs/src/lib.rs","matches":["1:pub fn secret_key() -> &'static str { (role declaration)"]}]}),
            &outside,
        ),
        // lspSearch row whose anchor lies elsewhere: only the row names the file.
        (
            json!({"operation":"references","path": other.join("rs"),"symbolName":"secret_key","line":1}),
            json!({"root": other, "workspaceRoot":"rs", "files":[{"path":"rs/src/lib.rs","matches":["1:pub fn secret_key() -> &'static str { (role declaration)"]}]}),
            &outside,
        ),
        // Inside the workspace rows name paths from the workspace.
        (
            json!({"operation":"match","path": work.join("rs")}),
            json!({"matchCount": 1, "files":[{"path":"rs/src/lib.rs","matches":["2:\"q8Zr2Lm5Xv9Tn4Bw7Kp1Hs3D\" (in 0)"]}]}),
            &inside,
        ),
        (
            json!({"operation":"references","path": work.join("rs"),"symbolName":"secret_key","line":1}),
            json!({"workspaceRoot":"rs", "files":[{"path":"rs/src/lib.rs","matches":["1:pub fn secret_key() -> &'static str { (role declaration)"]}]}),
            &inside,
        ),
    ];
    for (query, data, cited) in cases {
        let files = CitedFiles::read(&query, &data, &paths, &security, SystemTime::now());
        let judged: Vec<&Path> = files
            .files
            .values()
            .filter_map(|file| match file {
                Cited::Judged(source) => source.as_deref().map(JudgedText::path),
                Cited::Folder | Cited::Unjudged(_) => None,
            })
            .collect();
        assert_eq!(
            judged,
            vec![cited.as_path()],
            "query {query} row {data}: every file the row cites, and only it, is judged whole"
        );
        let mut shown = data.clone();
        mask_sources(&query, &mut shown, &paths, &security, SystemTime::now());
        assert!(
            shown.get("warnings").is_none(),
            "a judged file's text is not withheld: {shown}"
        );
    }
}

/// How a file a tool matched stops being readable before its row is masked.
fn unreadable(case: &str, file: &Path) {
    match case {
        "gone" => std::fs::remove_file(file).expect("remove"),
        "a dangling link" => {
            std::fs::remove_file(file).expect("remove");
            #[cfg(unix)]
            std::os::unix::fs::symlink("nowhere", file).expect("link");
        }
        "binary" => std::fs::write(file, b"\0\x01\x02\0\0\x03").expect("binary"),
        "past the limit" => std::fs::OpenOptions::new()
            .write(true)
            .open(file)
            .expect("open")
            .set_len(1 << 40)
            .expect("grow"),
        other => panic!("unknown case {other}"),
    }
}

/// A cited file that cannot be read and judged when its row is masked shows
/// no text: the row keeps its paths, lines, counts and closed values, says
/// what it withheld, and still shows the files that were judged.
#[test]
fn a_cited_file_that_cannot_be_judged_shows_no_text() {
    const VALUE: &str = "q8Zr2Lm5Xv9Tn4Bw7Kp1Hs3D";
    // Its own value: judging the other file hides nothing of the lost one.
    const KEPT: &str = "m4Yc7Rt2Wq9Jd6Fx1Gb8Ln5S";
    for case in ["gone", "a dangling link", "binary", "past the limit"] {
        let dir = tempfile::tempdir().expect("tempdir");
        let work = dir.path().canonicalize().expect("canonical tempdir");
        std::fs::write(work.join("lost.rs"), SOURCE).expect("write source");
        std::fs::write(work.join("kept.rs"), SOURCE.replace(VALUE, KEPT)).expect("write source");
        let paths = PathPolicy::new(PathPolicyConfig {
            workspace_root: Some(work.clone()),
            ..Default::default()
        })
        .expect("policy");
        let security = ContentSecurity::new();
        let group = |name: &str, value: &str| {
            json!({"path": name, "matchCount": 1, "parser": "rs", "matches": [
                format!("2:\"{value}\" (in 0)"),
                {"line": 2, "column": 20, "kind": "string", "value": value},
            ], "declarations": ["1:pub fn secret_key() -> &'static str {"]})
        };
        let row =
            json!({"matchCount": 2, "files": [group("lost.rs", VALUE), group("kept.rs", KEPT)]});
        unreadable(case, &work.join("lost.rs"));

        let mut shown = row.clone();
        let query = json!({"operation": "match", "path": work.clone()});
        mask_sources(&query, &mut shown, &paths, &security, SystemTime::now());
        assert!(!shown.to_string().contains(VALUE), "{case}: {shown}");
        assert!(!shown.to_string().contains(KEPT), "{case}: {shown}");
        let (lost, kept) = (&shown["files"][0], &shown["files"][1]);
        assert!(!lost.to_string().contains("secret_key"), "{case}: {lost}");
        assert_eq!(lost["path"], "lost.rs", "{case}");
        assert_eq!(lost["matchCount"], 1, "{case}");
        assert_eq!(lost["parser"], "rs", "{case}");
        assert_eq!(lost["matches"][1]["kind"], "string", "{case}");
        assert_eq!(lost["matches"][1]["column"], 20, "{case}");
        assert!(
            lost["matches"][0]
                .as_str()
                .is_some_and(|hit| hit.starts_with("2:")),
            "{case}: a hit keeps its line: {lost}"
        );
        assert_eq!(
            kept["declarations"], row["files"][1]["declarations"],
            "{case}"
        );
        assert_eq!(shown["redacted"], true, "{case}");
        assert!(
            shown["warnings"].to_string().contains("lost.rs"),
            "{case}: the row says what it withheld: {shown}"
        );

        // A row about the file its query names, with no path of its own.
        let query = json!({"operation": "hover", "path": work.join("lost.rs")});
        let mut hover = json!({"hover": {"contents": {"value": VALUE}, "line": 2}});
        mask_sources(&query, &mut hover, &paths, &security, SystemTime::now());
        assert!(!hover.to_string().contains(VALUE), "{case}: {hover}");
        assert_eq!(hover["hover"]["line"], 2, "{case}: {hover}");
    }
}

/// A row can show text of a file as it was before a change made while the row
/// ran: the new text no longer says that text is a secret, so none of it is
/// shown. A file written just before the row, or dated ahead, is judged.
#[test]
fn a_file_that_changes_while_its_row_runs_shows_no_text() {
    const VALUE: &str = "q8Zr2Lm5Xv9Tn4Bw7Kp1Hs3D";
    let dir = tempfile::tempdir().expect("tempdir");
    let work = dir.path().canonicalize().expect("canonical tempdir");
    let file = work.join("a.rs");
    let paths = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(work.clone()),
        ..Default::default()
    })
    .expect("policy");
    let query = json!({"operation": "match", "path": work});
    let shown = |started: SystemTime| {
        let mut row = json!({"files": [{"path": "a.rs", "matches": [format!("1:\"{VALUE}\"")]}]});
        mask_sources(&query, &mut row, &paths, &ContentSecurity::new(), started);
        row
    };

    std::fs::write(&file, "fn harmless() {}\n").expect("write");
    let row = shown(SystemTime::now());
    assert!(row.to_string().contains(VALUE), "written before: {row}");
    assert!(row.get("warnings").is_none(), "{row}");

    let ahead = SystemTime::now() + std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .append(true)
        .open(&file)
        .and_then(|file| file.set_modified(ahead))
        .expect("date the file ahead");
    let row = shown(SystemTime::now());
    assert!(row.to_string().contains(VALUE), "dated ahead: {row}");

    let started = SystemTime::now();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&file, "fn rewritten() {}\n").expect("rewrite");
    let row = shown(started);
    assert!(!row.to_string().contains(VALUE), "{row}");
    assert_eq!(row["redacted"], true, "{row}");
    assert_eq!(row["files"][0]["path"], "a.rs", "{row}");
    let warnings = row["warnings"].to_string();
    assert!(
        warnings.contains("a.rs") && warnings.contains("changed"),
        "{row}"
    );
}

#[test]
fn mask_sources_hides_clipped_long_lines_and_sub_node_secret_captures() {
    const SECRET: &str = "q8Zr2Lm5Xv9Tn4Bw7Kp1Hs3D";
    let partial = &SECRET[..14];
    let dir = tempfile::tempdir().expect("tempdir");
    let work = dir.path().canonicalize().expect("canonical tempdir");
    std::fs::write(work.join("clip.rs"), SOURCE).expect("write source");
    let paths = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(work.clone()),
        ..Default::default()
    })
    .expect("policy");
    let security = ContentSecurity::new();

    let query = json!({"operation": "match", "path": work});
    let mut row = json!({
        "matchCount": 2,
        "files": [{
            "path": "clip.rs",
            "matches": [
                format!("2:    let password = \"{partial}..."),
                {"line": 2, "value": partial, "metavars": {"P": partial}},
                "1:pub fn secret_key() -> &'static str {"
            ]
        }]
    });
    mask_sources(&query, &mut row, &paths, &security, SystemTime::now());
    let rendered = row.to_string();
    assert!(
        !rendered.contains(partial),
        "clipped long line and sub-node secret prefix must be masked: {rendered}"
    );
    assert_eq!(row["redacted"], true);
    assert_eq!(
        row["files"][0]["matches"][2],
        "1:pub fn secret_key() -> &'static str {"
    );
}
