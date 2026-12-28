//! A tool's page as clasify judges it ([`read_rows`]): a history item read
//! to its last page and judged by hunk (scout study C3), and span rows
//! (lspSearch callers, structureSearch symbols and matches) carrying the
//! lines they span (scout study C4). The shapes follow the study's saved
//! replies: pull request 3877 of pallets/click paged in four windows with
//! `src/click/core.py` cut across two, and the callers of `validate_read`.
use super::*;
use octocode_runtime_base::config::ConfigOutput;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static CONFIG: std::sync::LazyLock<ConfigOutput> = std::sync::LazyLock::new(|| {
    use octocode_runtime_base::config::{ConfigInput, FileInput, RuntimeSurface, resolve_config};
    let missing = |path: &str| FileInput::Missing { path: path.into() };
    resolve_config(&ConfigInput {
        env: Default::default(),
        cwd: "/synthetic/cwd".into(),
        os_home: "/synthetic".into(),
        global_env: missing("/synthetic/.octocode/.env"),
        project_env: missing("/synthetic/cwd/.octocode/.env"),
        config_file: missing("/synthetic/.octocode/.octocoderc"),
        project_config_file: missing("/synthetic/cwd/.octocode/.octocoderc"),
        runtime_surface: RuntimeSurface::Cli,
    })
});

static LIMITS: RuntimeLimits = RuntimeLimits::DEFAULT;

/// A reader of canned pages: local files by path, one data page per span
/// tool, and history pages keyed by the row that reads them. Every row it
/// runs is recorded.
struct Canned {
    security: ContentSecurity,
    paths: PathPolicy,
    availability: ToolAvailability,
    files: BTreeMap<String, String>,
    rows: Value,
    history: Vec<(Value, Value)>,
    limit: usize,
    ran: Mutex<Vec<(ToolId, Value)>>,
}

impl Canned {
    fn new() -> Self {
        Self {
            security: ContentSecurity::new(),
            paths: PathPolicy::new(Default::default()).expect("policy"),
            availability: ToolAvailability::resolve(
                &CONFIG,
                octocode_runtime_base::config::RuntimeSurface::Cli,
            ),
            files: BTreeMap::new(),
            rows: Value::Null,
            history: Vec::new(),
            limit: usize::MAX,
            ran: Mutex::new(Vec::new()),
        }
    }

    fn ran(&self, tool: ToolId) -> Vec<Value> {
        self.ran
            .lock()
            .expect("ran")
            .iter()
            .filter(|(id, _)| *id == tool)
            .map(|(_, row)| row.clone())
            .collect()
    }
}

fn context() -> ExecutionContext {
    ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(Instant::now() + Duration::from_secs(60)),
        response_window: None,
        github_credential: None,
    }
}

impl SourceReader for Canned {
    fn paths(&self) -> &PathPolicy {
        &self.paths
    }
    fn read_paths(&self) -> &PathPolicy {
        &self.paths
    }
    fn security(&self) -> &ContentSecurity {
        &self.security
    }
    fn config(&self) -> &ConfigOutput {
        &CONFIG
    }
    fn limits(&self) -> &RuntimeLimits {
        &LIMITS
    }
    fn home(&self) -> &Path {
        panic!("rows read no home")
    }
    fn handle(&self) -> &tokio::runtime::Handle {
        panic!("rows run no runtime")
    }
    fn availability(&self) -> &ToolAvailability {
        &self.availability
    }
    fn evaluator(&self) -> &Evaluator {
        panic!("rows judge nothing")
    }
    fn output(
        &self,
        _tool: ToolId,
    ) -> &'static dyn octocode_runtime_base::response::output::ToolOutput {
        &octocode_runtime_base::response::output::SharedOutput
    }
    fn execute(
        &self,
        tool: ToolId,
        query: &CheckedQuery,
        _: &ExecutionContext,
    ) -> Result<(Sanitized, Option<String>), ExecutionError> {
        let row: Value = (**query).clone();
        self.ran.lock().expect("ran").push((tool, row.clone()));
        let data = match tool {
            ToolId::LocalFetch => match self.files.get(row["path"].as_str().unwrap_or_default()) {
                Some(text) => json!({"path": row["path"], "content": text}),
                None => {
                    let failed = json!({"error": "No such file."});
                    let state = json!({"results":[{"index":0,"status":"error","data":failed}]});
                    return Ok((Sanitized::sealed(state), None));
                }
            },
            ToolId::GhGetHistoryItem => self
                .history
                .iter()
                .find(|(read, _)| read["include"] == row["include"])
                .map(|(_, page)| page.clone())
                .expect("a canned history page"),
            _ => self.rows.clone(),
        };
        let state = json!({"results":[{"index":0,"status":"success","data":data}]});
        Ok((Sanitized::sealed(state), Some("digest".into())))
    }
    fn artifact_preview_destinations(
        &self,
        _: &octocode_contract_types::ArtifactSearchQuery,
    ) -> Result<Vec<Value>, ClassificationError> {
        panic!("rows preview no registry")
    }
    fn retained_github_identity(
        &self,
        _: &ExecutionContext,
    ) -> Result<Option<String>, ClassificationError> {
        Ok(None)
    }
    fn validate_retained_github_identity(
        &self,
        _: Option<&str>,
        _: &ExecutionContext,
    ) -> Result<(), ClassificationError> {
        Ok(())
    }
    fn text_capture_limit(&self) -> usize {
        self.limit
    }
    fn capture_local_text(
        &self,
        _: &Value,
        _: &ExecutionContext,
    ) -> Result<(String, PathBuf, String), ClassificationError> {
        panic!("rows capture no resource")
    }
    fn capture_github_content(
        &self,
        _: &Value,
        _: &ExecutionContext,
        _: usize,
    ) -> Result<octocode_github::ContentResponse, ClassificationError> {
        panic!("rows capture no resource")
    }
}

/// A numbered patch hunk as ghGetHistoryItem shows it: its header, then
/// `lines` added lines from `start` on.
fn hunk(start: u64, lines: u64, text: &str) -> String {
    let mut hunk = format!("@@ -{start},0 +{start},{lines} @@ {text}\n");
    for line in start..start + lines {
        hunk.push_str(&format!("{line} +{text} line {line}\n"));
    }
    hunk
}

const PR: &str = r#"{"operation":"pullRequest","owner":"pallets","repo":"click","number":3877,"sections":["patches"]}"#;

/// The read of page `n` (`n` ≥ 2) of the item: the first page's row, told
/// apart by a field the reader's own next row states.
fn page_row(n: usize) -> Value {
    let mut row = json_fixture(PR);
    row["include"] = json!([format!("page{n}/**"), "**"]);
    row
}

fn walk_call(n: usize) -> Value {
    json!({"tool":"ghGetHistoryItem","kind":"continued","input":{"queries":[page_row(n)]}})
}

/// One page of pull request 3877: its files, and the call to page `next`.
fn pr_page(files: Value, next: Option<usize>) -> Value {
    let mut item = json!({"number": 3877, "files": files});
    if let Some(next) = next {
        item["next"] = json!({"nextPage": walk_call(next)});
    }
    json!({"owner":"pallets","repo":"click","pullRequests":[item]})
}

/// Pull request 3877 in four pages: two whole files, then a file with two
/// hunks and the first part of `src/click/core.py` (12 hunks, cut inside
/// its seventh), the rest of it, and the test files.
fn pr_3877() -> (Vec<Value>, usize) {
    let core: Vec<String> = (0..12).map(|at| hunk(100 * (at + 1), 4, "core")).collect();
    let (head, tail) = core.split_at(7);
    let (cut_head, cut_tail) =
        tail[0].split_at(tail[0].find("802").expect("a line of the cut hunk"));
    let first_part = format!("{}{cut_head}", head.concat());
    let second_part = format!("{cut_tail}{}", tail[1..].concat());
    let pages = vec![
        pr_page(
            json!([
                {"path":"CHANGES.md","patch":hunk(6, 13, "changes")},
                {"path":"docs/parameters.md","patch":hunk(31, 20, "docs")}
            ]),
            Some(2),
        ),
        pr_page(
            json!([
                {"path":"docs/upgrade-guides.md","patch":format!("{}{}", hunk(16, 1, "guide"), hunk(40, 1, "guide"))},
                {"path":"src/click/core.py","patch":first_part,"patchPagination":{"unit":"chars","offset":0,"length":10,"total":20,"hasMore":true}}
            ]),
            Some(3),
        ),
        pr_page(
            json!([
                {"path":"src/click/core.py","patch":second_part,"patchPagination":{"unit":"chars","offset":10,"length":10,"total":20,"hasMore":false}}
            ]),
            Some(4),
        ),
        pr_page(
            json!([
                {"path":"tests/test_arguments.py","patch":hunk(100, 30, "arguments")},
                {"path":"tests/test_deprecations.py","patch":hunk(1, 36, "deprecations")},
                {"path":"tests/test_options.py","patch":format!("{}{}{}", hunk(5, 2, "options"), hunk(60, 2, "options"), hunk(140, 2, "options"))}
            ]),
            None,
        ),
    ];
    // Hunks: 1 + 1 + 2 + 12 + 1 + 1 + 3.
    (pages, 21)
}

fn history_reader(pages: &[Value]) -> Canned {
    let mut reader = Canned::new();
    reader.history = pages
        .iter()
        .enumerate()
        .map(|(at, page)| {
            let row = if at == 0 {
                json_fixture(PR)
            } else {
                page_row(at + 1)
            };
            (row, page.clone())
        })
        .collect();
    reader
}

/// The hunk rows the judged page lists for the item: what its units are.
fn hunk_rows(data: &Value) -> Vec<Value> {
    data["pullRequests"][0]["files"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// A pull request over several pages is judged whole: every page is read,
/// each hunk is a row of its own (a hunk a window cut rejoined), and no walk
/// is left over to look like the whole item (scout study C3: page 1 alone
/// was 2 of 7 files and stated complete coverage).
#[test]
fn a_history_item_is_judged_on_every_page_hunk_by_hunk() {
    let (pages, hunks) = pr_3877();
    let reader = history_reader(&pages);
    let (data, _) = read_rows(
        ToolId::GhGetHistoryItem,
        &json_fixture(PR),
        None,
        &|_| Ok(()),
        &reader,
        &context(),
    )
    .expect("read");
    assert_eq!(
        reader.ran(ToolId::GhGetHistoryItem).len(),
        pages.len(),
        "every page is read: {data:#}"
    );
    let rows = hunk_rows(&data);
    assert_eq!(rows.len(), hunks, "one row per hunk: {data:#}");
    // Each row is one whole hunk: its header first, its own line, and every
    // patch line of every page is in exactly one row.
    let header_count = |text: &str| text.lines().filter(|line| line.starts_with("@@ -")).count();
    for row in &rows {
        let patch = row["patch"].as_str().expect("patch");
        assert!(patch.starts_with("@@ -"), "{row:#}");
        assert_eq!(header_count(patch), 1, "{row:#}");
        assert!(row["line"].as_u64().is_some(), "{row:#}");
        assert!(row.get("patchPagination").is_none(), "{row:#}");
    }
    let lines = |text: &str| {
        text.lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let served: Vec<String> = pages
        .iter()
        .flat_map(|page| {
            page["pullRequests"][0]["files"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .flat_map(|file| lines(file["patch"].as_str().unwrap_or_default()))
        .collect();
    let judged: Vec<String> = rows
        .iter()
        .flat_map(|row| lines(row["patch"].as_str().unwrap_or_default()))
        .collect();
    assert_eq!(judged, served, "every patch line, once, in page order");
    assert!(data["pullRequests"][0].get("next").is_none(), "{data:#}");
    assert!(data.get("next").is_none(), "{data:#}");
}

/// A walk the capture limit stops reads no further, keeps the call that
/// reads on as the page's own next page, and says what was not judged.
#[test]
fn a_walk_the_capture_limit_stops_offers_the_rest_and_says_so() {
    let (pages, _) = pr_3877();
    let mut reader = history_reader(&pages);
    // Room for the first page only.
    reader.limit = crate::row_units::serialized_chars(&pages[0]);
    let (data, _) = read_rows(
        ToolId::GhGetHistoryItem,
        &json_fixture(PR),
        None,
        &|_| Ok(()),
        &reader,
        &context(),
    )
    .expect("read");
    let read = reader.ran(ToolId::GhGetHistoryItem).len();
    assert!(read < pages.len(), "the limit stops the walk: {data:#}");
    let next = &data["next"]["nextPage"];
    assert_eq!(next["tool"], "ghGetHistoryItem", "{data:#}");
    assert_eq!(next, &walk_call(read + 1), "the rest is offered: {data:#}");
    let warned = data["warnings"].to_string();
    assert!(
        warned.contains(&format!("{}-character capture limit", reader.limit)),
        "{data:#}"
    );
    assert!(warned.contains("not judged"), "{data:#}");
}

/// The hunk rows a judged page lists for the item, by path and line.
fn hunk_keys(data: &Value) -> Vec<(String, u64)> {
    hunk_rows(data)
        .iter()
        .map(|row| {
            (
                row["path"].as_str().unwrap_or_default().to_owned(),
                row["line"].as_u64().unwrap_or_default(),
            )
        })
        .collect()
}

/// A walk the row's budget stops judges the most pages it may (each check
/// sees the item as it is judged, by hunk), keeps the call to the first
/// page past the budget as the page's own next page, and names the budget
/// and what was not judged. Each bound in turn: the pages judged are the
/// longest run of pages whose hunks the budget holds.
#[test]
fn a_walk_the_budget_stops_judges_what_it_covers_and_offers_the_rest() {
    let (pages, hunks) = pr_3877();
    // The hunks the first `n` pages hold, joined as the walk joins them.
    let whole = |n: usize| {
        let mut cut = pages[..n].to_vec();
        if let Some(item) = cut
            .last_mut()
            .and_then(|last| last["pullRequests"][0].as_object_mut())
        {
            item.shift_remove("next");
        }
        let reader = history_reader(&cut);
        let (data, _) = read_rows(
            ToolId::GhGetHistoryItem,
            &json_fixture(PR),
            None,
            &|_| Ok(()),
            &reader,
            &context(),
        )
        .expect("read");
        hunk_keys(&data)
    };
    for bound in 1..hunks {
        let reader = history_reader(&pages);
        let admits = |data: &Value| {
            let rows = hunk_rows(data).len();
            if rows <= bound {
                Ok(())
            } else {
                Err(format!("{bound} hunks"))
            }
        };
        let (data, _) = read_rows(
            ToolId::GhGetHistoryItem,
            &json_fixture(PR),
            None,
            &admits,
            &reader,
            &context(),
        )
        .expect("read");
        // The longest run of pages the bound holds.
        let fits = (1..=pages.len())
            .take_while(|&n| whole(n).len() <= bound)
            .last()
            .unwrap_or(1);
        assert_eq!(hunk_keys(&data), whole(fits), "bound {bound}: {data:#}");
        if fits < pages.len() {
            assert_eq!(
                data["next"]["nextPage"],
                walk_call(fits + 1),
                "bound {bound}: {data:#}"
            );
            let warned = data["warnings"].to_string();
            assert!(warned.contains(&format!("({bound} hunks)")), "{data:#}");
            assert!(warned.contains("not judged"), "{data:#}");
        }
    }
}

/// A first page past the budget is the whole read: no later page is read
/// to price an item the row may not judge, and its next page is offered.
#[test]
fn a_first_page_past_the_budget_reads_no_other_page() {
    let (pages, _) = pr_3877();
    let reader = history_reader(&pages);
    let (data, _) = read_rows(
        ToolId::GhGetHistoryItem,
        &json_fixture(PR),
        None,
        &|_| Err("maxRequests is 1".to_owned()),
        &reader,
        &context(),
    )
    .expect("read");
    assert_eq!(reader.ran(ToolId::GhGetHistoryItem).len(), 1, "{data:#}");
    assert_eq!(data["next"]["nextPage"], walk_call(2), "{data:#}");
    assert!(
        data["warnings"].to_string().contains("maxRequests is 1"),
        "{data:#}"
    );
}

const CORE: &str = "src/click/core.py";

/// `whole` cut by chars at two points inside lines (never after a line
/// end), as ghGetHistoryItem cuts a patch no window holds a line end of:
/// its three parts and the char offset each starts at.
fn cut_in_mid_line(whole: &str) -> Vec<(String, usize)> {
    let chars: Vec<char> = whole.chars().collect();
    let in_line = |mut at: usize| {
        while chars[at - 1] == '\n' || chars[at] == '\n' {
            at += 1;
        }
        at
    };
    let cuts = [
        0,
        in_line(chars.len() / 3),
        in_line(2 * chars.len() / 3),
        chars.len(),
    ];
    cuts.windows(2)
        .map(|cut| (chars[cut[0]..cut[1]].iter().collect(), cut[0]))
        .collect()
}

/// The page holding `part` of `src/click/core.py`, with its window as the
/// tool states it (per-file chars).
fn core_part((part, offset): &(String, usize), total: usize) -> Value {
    let length = part.chars().count();
    json!({"path": CORE, "patch": part, "patchPagination": {
        "unit": "chars", "offset": offset, "length": length, "total": total,
        "hasMore": offset + length < total
    }})
}

/// A changed file a window cut inside a line, over three pages, rejoins as
/// the tool cut it: its hunks rebuild the patch byte for byte, and every
/// hunk names the file once. Joining the continuation row's every string
/// field made the path `src/click/core.py\nsrc/click/core.py`, and a line
/// break between the parts split the cut line in two (pallets/click#3877).
#[test]
fn a_file_cut_inside_a_line_rejoins_byte_identically_under_one_path() {
    let whole = (0..6)
        .map(|at| hunk(100 * (at + 1), 3, "ünïcode"))
        .collect::<String>()
        .trim_end()
        .to_owned();
    let total = whole.chars().count();
    let parts = cut_in_mid_line(&whole);
    let pages = vec![
        pr_page(
            json!([{"path":"CHANGES.md","patch":hunk(6, 2, "changes")}, core_part(&parts[0], total)]),
            Some(2),
        ),
        pr_page(json!([core_part(&parts[1], total)]), Some(3)),
        pr_page(
            json!([core_part(&parts[2], total), {"path":"tests/test_options.py","patch":hunk(5, 2, "options")}]),
            None,
        ),
    ];
    let reader = history_reader(&pages);
    let (data, _) = read_rows(
        ToolId::GhGetHistoryItem,
        &json_fixture(PR),
        None,
        &|_| Ok(()),
        &reader,
        &context(),
    )
    .expect("read");
    let rows = hunk_rows(&data);
    let core: Vec<&Value> = rows.iter().filter(|row| row["path"] == CORE).collect();
    let paths: Vec<&Value> = rows.iter().map(|row| &row["path"]).collect();
    assert_eq!(
        paths.len() - core.len(),
        2,
        "every row names one file: {paths:?}"
    );
    // A hunk row is the hunk without its line end; the hunks rebuild the
    // patch exactly.
    let rebuilt = core
        .iter()
        .map(|row| row["patch"].as_str().expect("patch"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(rebuilt, whole, "the patch the pages cut, rebuilt: {data:#}");
    assert_eq!(core.len(), 6, "one row per hunk: {data:#}");
}

/// The callers of `validate_read`, as lspSearch lists them: a span and a
/// name per caller.
fn callers() -> (Canned, Value) {
    let mut reader = Canned::new();
    reader.files.insert(
        "src/messages.rs".into(),
        "use x;\nfn without_repeated_run(path: &Path) -> bool {\n    let ok = paths.validate_read(path).is_ok();\n    ok\n}\n".into(),
    );
    reader.files.insert(
        "src/walk.rs".into(),
        "fn admits(path: &Path) -> Result<(), Error> {\n    paths.validate_read(path)?;\n    Ok(())\n}\n".into(),
    );
    // A row as the tool states it (an object), and as it publishes (a string).
    reader.rows = json!({"files":[
        {"path":"src/messages.rs","matches":[{"symbolName":"without_repeated_run","kind":"function","line":2,"endLine":5,"sites":[{"line":3,"column":20}]}]},
        {"path":"src/walk.rs","matches":["1-4:function admits (at 2:11)"]}
    ]});
    let query =
        json!({"operation":"callers","path":"src/path.rs","symbolName":"validate_read","line":130});
    (reader, query)
}

/// Every line of `lines..=last` of `text` is in `value`, and the value
/// states the hit's first line.
fn holds_lines(entry: &Value, text: &str, (first, last): (u64, u64)) {
    let value = entry["value"].as_str().expect("value");
    for (number, line) in (1_u64..).zip(text.lines()) {
        if (first..=last).contains(&number) {
            assert!(
                value.contains(line),
                "line {number} {line:?} missing: {entry:#}"
            );
        }
    }
    assert_eq!(entry["line"], json!(first), "{entry:#}");
}

/// lspSearch callers are judged on the code of each caller's span, not its
/// name (scout study C4: names alone gave 2/0/65 TP/FP/FN): each caller is
/// a hit whose window is its enclosing function, named by its declaration.
#[test]
fn lsp_callers_carry_the_lines_of_each_callers_span() {
    let (reader, query) = callers();
    let (data, _) = read_rows(
        ToolId::LspSearch,
        &query,
        None,
        &|_| Ok(()),
        &reader,
        &context(),
    )
    .expect("read");
    for (at, (path, span)) in [("src/messages.rs", (2, 5)), ("src/walk.rs", (1, 4))]
        .into_iter()
        .enumerate()
    {
        let row = &data["files"][at];
        let entry = &row["matches"][0];
        holds_lines(entry, &reader.files[path], span);
        assert_eq!(entry["endLine"], json!(span.1), "{row:#}");
        let named = &row["declarations"][0];
        assert_eq!(
            (&named["line"], &named["endLine"]),
            (&json!(span.0), &json!(span.1)),
            "{row:#}"
        );
        assert!(
            named["name"]
                .as_str()
                .is_some_and(|name| name.contains(" (at ")),
            "{row:#}"
        );
    }
    // Each file is read once, whole, through localFetch.
    assert_eq!(reader.ran(ToolId::LocalFetch).len(), 2);
}

/// A file whose lines cannot be read keeps its rows, and the page says its
/// units are judged on names only.
#[test]
fn a_caller_file_that_cannot_be_read_is_disclosed() {
    let (mut reader, query) = callers();
    reader.files.remove("src/walk.rs");
    let (data, _) = read_rows(
        ToolId::LspSearch,
        &query,
        None,
        &|_| Ok(()),
        &reader,
        &context(),
    )
    .expect("read");
    assert_eq!(
        data["files"][1]["matches"][0],
        "1-4:function admits (at 2:11)"
    );
    let warned = data["warnings"].to_string();
    assert!(warned.contains("src/walk.rs"), "{data:#}");
    assert!(warned.contains("name and span only"), "{data:#}");
    holds_lines(
        &data["files"][0]["matches"][0],
        &reader.files["src/messages.rs"],
        (2, 5),
    );
}

/// structureSearch symbols are judged on each declaration's lines (a
/// member's too), and a match on the innermost declaration holding it
/// (scout study C4: symbols recall 0.60 on rows against 0.94 on spans). The
/// rows are read as the tool states them (objects, members nested) and as
/// they publish (outline strings).
#[test]
fn structure_symbols_and_matches_carry_their_declarations_lines() {
    let text = "use std::sync::Mutex;\nfn read_epoch(path: &Path) -> u64 {\n    let lock = LOCK.lock();\n    let meta = std::fs::metadata(path);\n    meta.len()\n}\nfn other() {}\n";
    let mut reader = Canned::new();
    reader.files.insert("src/epoch.rs".into(), text.into());
    let symbols = json!({"operation":"symbols","path":"src"});
    let stated = json!([
        {"symbolName":"read_epoch","kind":"function","line":2,"endLine":6,"docStartLine":1,
         "members":[{"symbolName":"lock","kind":"variable","line":3,"endLine":3}]},
        {"symbolName":"other","kind":"function","line":7,"endLine":7}
    ]);
    let published = json!([
        "2-6:function read_epoch (doc 1)",
        "3:  variable lock",
        "7:function other"
    ]);
    for listed in [stated, published] {
        reader.rows = json!({"files":[{"path":"src/epoch.rs","symbols":listed}]});
        let (data, _) = read_rows(
            ToolId::StructureSearch,
            &symbols,
            None,
            &|_| Ok(()),
            &reader,
            &context(),
        )
        .expect("read");
        let row = &data["files"][0];
        assert!(row.get("symbols").is_none(), "{row:#}");
        let spans = [(2, 6), (3, 3), (7, 7)];
        for (at, span) in spans.into_iter().enumerate() {
            holds_lines(&row["matches"][at], text, span);
        }
        assert_eq!(
            row["declarations"].as_array().map(Vec::len),
            Some(spans.len()),
            "{row:#}"
        );
    }

    let matched = json!({"operation":"match","path":"src","rule":{"pattern":"$X.lock()"}});
    let stated = json!({"declarations":[{"symbolName":"read_epoch","kind":"function","line":2,"endLine":6}],"matches":[{"line":3,"column":16,"value":"LOCK.lock()","enclosing":0}]});
    let published =
        json!({"declarations":["2-6:function read_epoch"],"matches":["3:LOCK.lock() (in 0)"]});
    for listed in [stated, published] {
        let mut row = listed.clone();
        row["path"] = json!("src/epoch.rs");
        reader.rows = json!({ "files": [row] });
        let (data, _) = read_rows(
            ToolId::StructureSearch,
            &matched,
            None,
            &|_| Ok(()),
            &reader,
            &context(),
        )
        .expect("read");
        let entry = &data["files"][0]["matches"][0];
        assert_eq!(entry["line"], json!(3), "{entry:#}");
        // The hit's window is its whole declaration, line by line.
        let value = entry["value"].as_str().expect("value");
        for (number, line) in (1_u64..)
            .zip(text.lines())
            .filter(|(number, _)| (2..=6).contains(number))
        {
            assert!(value.contains(&format!("{number}:{line}")), "{entry:#}");
        }
        assert_eq!(data["files"][0]["declarations"], listed["declarations"]);
    }
}

/// A page whose rows already carry their lines (a references read, a tree
/// listing) reads no file.
#[test]
fn rows_with_their_own_lines_read_no_file() {
    let (mut reader, _) = callers();
    reader.rows =
        json!({"files":[{"path":"src/walk.rs","matches":["2:    paths.validate_read(path)?;"]}]});
    let query = json!({"operation":"references","path":"src/path.rs","symbolName":"validate_read","line":130});
    let (data, _) = read_rows(
        ToolId::LspSearch,
        &query,
        None,
        &|_| Ok(()),
        &reader,
        &context(),
    )
    .expect("read");
    assert_eq!(data, reader.rows);
    assert!(reader.ran(ToolId::LocalFetch).is_empty());
}
