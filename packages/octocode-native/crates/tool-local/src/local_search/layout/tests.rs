use super::super::local_search_query::{View, shows_span_columns};
use super::super::rows::project_match;
use super::costs::Owner;
use super::*;
use octocode_engine::types::{TextSearchFile, TextSearchMatch};
use octocode_test_support::json_fixture;
use std::collections::HashMap;
use std::sync::Arc;

fn hit(line: u32) -> TextSearchMatch {
    TextSearchMatch {
        deferred: None,
        line,
        first_line: line,
        last_line: None,
        column: 0,
        byte_offset: 0,
        match_len: 0,
        value: format!("needle {line}"),
        value_digest: [0; 32],
        rank: Some(1),
        window_start: None,
    }
}

/// Cutting every page prices each row once and each file entry once,
/// however many pages a file rides, and every page keeps within its
/// read bound.
#[test]
fn stream_pages_price_each_row_and_file_once() {
    let files = (0..30u32)
        .map(|n| TextSearchFile {
            sort_time: None,
            term_counts: Vec::new(),
            path: format!("src/f{n}.rs"),
            match_count: 40,
            counted: Default::default(),
            matches: (1..=40).map(|line| hit(line * 3)).collect(),
            source: None,
        })
        .collect::<Vec<_>>();
    let rows = std::cell::Cell::new(0usize);
    let entries = std::cell::Cell::new(0usize);
    let pages = stream_pages(
        &files,
        10,
        false,
        2_000,
        StreamCosts {
            file: &|_| {
                entries.set(entries.get() + 1);
                30
            },
            row: &|_, _| {
                rows.set(rows.get() + 1);
                25
            },
            name: &|_, _| RowName::None,
            joins: &|_, _| false,
            rows: &|index| files[index].matches.len(),
        },
        None,
        0,
    );
    assert!(pages.len() > 1, "{}", pages.len());
    assert_eq!(rows.get(), 30 * 40);
    assert_eq!(entries.get(), 30);
    let mut seen = 0;
    for page in &pages {
        seen += page.iter().map(|(_, range)| range.len()).sum::<usize>();
    }
    assert_eq!(seen, 30 * 40, "every row on exactly one page");
}

/// Chars a row takes in its reply, with its comma: the hit string the
/// response stage writes it as, or the object it stays.
fn published_row(row: &impl serde::Serialize) -> usize {
    let value = serde_json::to_value(row).expect("row");
    let size =
        |value: &serde_json::Value| octocode_engine::json_size::utf16_units(value).unwrap_or(0);
    match octocode_runtime_base::response::symbol_outline::hit_text(&value) {
        Some(text) => size(&serde_json::Value::String(text)) + 1,
        None => size(&value) + 1,
    }
}

/// A row is priced from its borrowed value exactly as the row the page
/// shows is published, with `column` only where the response keeps it.
#[test]
fn row_chars_price_the_row_as_shown() {
    let mut matched = hit(7);
    matched.value = "quote \" tab \t é 😀 needle".into();
    matched.column = 4;
    for span_columns in [false, true] {
        let row = project_match(&mut matched.clone(), span_columns);
        assert_eq!(row.column.is_some(), span_columns);
        assert_eq!(
            row_chars(&matched, span_columns),
            published_row(&row),
            "{span_columns}"
        );
    }
    // A window of a long line states its column in a view of any shape.
    matched.window_start = Some(2);
    for span_columns in [false, true] {
        let row = project_match(&mut matched.clone(), span_columns);
        assert_eq!(row.column, Some(5));
        assert_eq!(
            row_chars(&matched, span_columns),
            published_row(&row),
            "{span_columns}"
        );
    }
}

/// The chars a page cut charges for the names of rows `page` of `file`
/// (a file of `source`), the chars the published entry of those rows takes
/// for them, and that entry. The file is priced whole, as a scan prices it,
/// whatever rows its page holds.
fn priced_and_sent(
    source: &str,
    file: &TextSearchFile,
    page: std::ops::Range<usize>,
) -> (usize, usize, serde_json::Value) {
    use super::super::enclosing::{Outline, annotate_enclosing};
    let outline = Outline::of(source, "price-test/names.rs").expect("rust outline");
    let FilePrice::Owners(owners) = FilePrice::of(file, Some(&outline), None) else {
        panic!("an outlined file is priced by its owners");
    };
    // A deferred line (its text not read into the hit) is charged the same:
    // the row shows its source line, which the outline read.
    let mut deferred = file.clone();
    for matched in &mut deferred.matches {
        matched.value.clear();
        matched.deferred = Some(1);
    }
    assert_eq!(
        FilePrice::of(&deferred, Some(&outline), None),
        FilePrice::Owners(owners.clone()),
        "a deferred line is priced as the line it shows"
    );
    // Charged row by row, as one file entry lists them.
    let mut listed = super::costs::Listed::default();
    let charged = file.matches[page.clone()]
        .iter()
        .map(|m| {
            listed.charge(
                owners
                    .get(&(m.line, m.byte_offset))
                    .map_or(RowName::None, |owner| {
                        RowName::Owned(owner, super::entries::row_tagged(m, false))
                    }),
            )
        })
        .sum::<usize>();

    // The same rows as a page shows them, through the response stage.
    let root = std::path::Path::new("/price-test");
    let mut shown = vec![super::super::types::SearchFile {
        path: file.path.clone(),
        sorted_at: None,
        match_keys: Vec::new(),
        declarations: Vec::new(),
        matches: Some(
            file.matches[page]
                .iter()
                .map(|matched| project_match(&mut matched.clone(), false))
                .collect(),
        ),
        total_occurrences: None,
        total_matched_lines: None,
        term_counts: None,
        pagination: None,
        next: None,
        lines: None,
    }];
    let note = annotate_enclosing(
        &mut shown,
        None,
        root,
        &|_| super::super::sources::Expected::Fresh,
        HashMap::from([(root.join(&file.path), Some(outline))]),
        &octocode_runtime_base::security::ContentSecurity::new(),
        None,
    );
    assert_eq!(note, None);
    let mut data = serde_json::json!({"files": shown})
        .as_object()
        .expect("data")
        .clone();
    octocode_runtime_base::response::hoist::apply_on(
        octocode_runtime_base::id::ToolId::LocalSearch,
        &mut data,
    );
    let delivered = data["files"][0].clone();
    assert!(
        ["declarations", "matches"].iter().all(|list| {
            delivered[list]
                .as_array()
                .expect("a list")
                .iter()
                .all(serde_json::Value::is_string)
        }),
        "{delivered}"
    );
    // What the names add: the entry as delivered, less the entry without
    // its declarations and its rows' indexes, each row as it is published.
    let rows = octocode_runtime_base::response::symbol_outline::hit_rows(
        delivered["matches"].as_array().expect("rows"),
    )
    .expect("hits");
    let mut bare = delivered.clone();
    bare.as_object_mut()
        .expect("entry")
        .shift_remove("declarations");
    bare["matches"] = rows
        .into_iter()
        .map(|mut row| {
            for key in ["enclosing", "declaration"] {
                row.as_object_mut().expect("row").shift_remove(key);
            }
            octocode_runtime_base::response::symbol_outline::hit_text(&row)
                .map_or(row, serde_json::Value::String)
        })
        .collect();
    let size =
        |value: &serde_json::Value| octocode_engine::json_size::utf16_units(value).expect("size");
    let sent = size(&delivered) - size(&bare);
    (charged, sent, delivered)
}

/// `file` of hits at `(line, the hit's word)` of `source`, each row its
/// whole line.
fn hit_file(source: &str, hits: &[(u32, &str)]) -> TextSearchFile {
    let matches = hits
        .iter()
        .map(|(line, word)| {
            let text = source.lines().nth(*line as usize - 1).expect("a line");
            let byte = u32::try_from(text.find(word).expect("hit")).expect("byte");
            TextSearchMatch {
                byte_offset: byte,
                match_len: u32::try_from(word.len()).expect("length"),
                value: text.to_owned(),
                ..hit(*line)
            }
        })
        .collect::<Vec<_>>();
    TextSearchFile {
        sort_time: None,
        term_counts: Vec::new(),
        path: "src/names.rs".into(),
        match_count: u32::try_from(hits.len()).expect("count"),
        counted: Default::default(),
        matches,
        source: None,
    }
}

/// A page cut charges a file's names what the reply delivers for them: each
/// declaration as the outline string the response stage lists it by, with
/// its comma, and each row's `in` or `declares` tag in its hit string. The charge is
/// read from the delivered row, so it follows the form the stage sends.
#[test]
fn names_are_charged_as_the_declarations_the_reply_delivers() {
    // Six functions, a non-ASCII name among them: the first three are hit
    // in their bodies (each row names its own declaration around it), the
    // last three on their names (each row names the one it declares).
    let names = [
        "alpha",
        "beta",
        "größe_λ",
        "delta",
        "epsilon_with_a_long_name",
        "zeta",
    ];
    let source = names
        .iter()
        .map(|name| format!("pub fn {name}() {{\n    needle();\n}}\n"))
        .collect::<String>();
    let hits = names
        .iter()
        .zip(0u32..)
        .map(|(name, at)| {
            if at < 3 {
                (at * 3 + 2, "needle")
            } else {
                (at * 3 + 1, *name)
            }
        })
        .collect::<Vec<_>>();
    let file = hit_file(&source, &hits);
    let (charged, sent, delivered) = priced_and_sent(&source, &file, 0..hits.len());
    let listed = delivered["declarations"].as_array().expect("declarations");
    assert_eq!(listed.len(), names.len(), "{delivered}");
    assert_eq!(charged, sent, "{delivered}");
}

/// Whatever rows of a file a page holds, its names are charged as that page
/// prints them: a declaration without its name only where the hit that opens
/// it is on the page and no other hit there names it by index.
#[test]
fn each_page_of_a_file_is_charged_the_names_it_prints() {
    let source = "impl Holder {\n    pub fn first_with_a_long_name(&self) {\n        needle();\n        needle();\n    }\n    pub fn second(&self) {}\n}\npub fn third() {\n    needle();\n}\n";
    let hits = [
        (1, "Holder"),
        (2, "first_with_a_long_name"),
        (3, "needle"),
        (4, "needle"),
        (6, "second"),
        (8, "third"),
        (9, "needle"),
    ];
    let file = hit_file(source, &hits);
    let (mut nameless, mut named) = (0, 0);
    for from in 0..hits.len() {
        for to in from + 1..=hits.len() {
            let (charged, sent, delivered) = priced_and_sent(source, &file, from..to);
            assert_eq!(charged, sent, "rows {from}..{to}: {delivered}");
            for entry in delivered["declarations"].as_array().expect("declarations") {
                let entry = entry.as_str().expect("an entry");
                *(if entry.contains(' ') {
                    &mut named
                } else {
                    &mut nameless
                }) += 1;
            }
        }
    }
    assert!(nameless > 0 && named > 0, "{nameless} {named}");
}

/// A line that opens several declarations, and a window of a line too long
/// to show whole, are charged the index and the name their rows keep.
#[test]
fn a_line_of_several_declarations_is_charged_the_index_and_name_it_prints() {
    let source = "pub struct Pair { pub left: u32, pub right: u32 }\nstruct Alone;\nfn one() {} fn two() { one(); }\nfn long() { alone(); }\n";
    let mut file = hit_file(
        source,
        &[(1, "right"), (2, "Alone"), (3, "two"), (4, "long")],
    );
    let window = file.matches.last_mut().expect("the long line's hit");
    window.value = "fn long() {".into();
    window.window_start = Some(0);
    for from in 0..4 {
        for to in from + 1..=4 {
            let (charged, sent, delivered) = priced_and_sent(source, &file, from..to);
            assert_eq!(charged, sent, "rows {from}..{to}: {delivered}");
        }
    }
    let (_, _, delivered) = priced_and_sent(source, &file, 0..4);
    assert_eq!(
        delivered["declarations"],
        serde_json::json!([
            "1:struct Pair",
            "1:property right",
            "2:struct",
            "3:function two",
            "4:function long"
        ]),
        "{delivered}"
    );
}

/// The page of `files` at row `offset` cut over `root` with `known` prices
/// (by index into `files`), from the file holding that row on, as a ranked
/// scan's page is: the layout (indexes into `files`), every price known
/// after the cut, and the files it outlined. Each row's declaration is
/// named on the line before it, unless the files are `nameless`.
fn cut_page(
    root: &std::path::Path,
    files: &[TextSearchFile],
    offset: usize,
    known: HashMap<usize, FilePrice>,
    nameless: bool,
) -> (Layout, HashMap<usize, FilePrice>, Vec<usize>) {
    let paths = octocode_runtime_base::test_support::workspace_policy(root);
    let (mut first, mut before) = (0, 0);
    while first + 1 < files.len() && before + files[first].matches.len() <= offset {
        before += files[first].matches.len();
        first += 1;
    }
    let mut parsed = octocode_engine::types::TextSearchResult {
        files: files[first..].to_vec(),
        stats: Default::default(),
    };
    let mut outlined = Vec::new();
    let mut outline = |asked: &[(usize, &TextSearchFile)]| {
        Ok(asked
            .iter()
            .map(|&(index, file)| {
                outlined.push(index + first);
                let owners = file
                    .matches
                    .iter()
                    .filter(|_| !nameless)
                    .map(|m| {
                        (
                            (m.line, m.byte_offset),
                            Owner {
                                listed: Box::new([(m.line, 56)]),
                                enclosing: Some(0),
                                declared: None,
                                opens: None,
                            },
                        )
                    })
                    .collect();
                (index, FilePrice::Owners(Arc::new(owners)))
            })
            .collect())
    };
    let known = known
        .into_iter()
        .filter_map(|(index, price)| Some((index.checked_sub(first)?, price)))
        .collect();
    let mut pricing = NamePricing::new(known, &mut outline);
    let request = query(serde_json::json!({}));
    let mut layout = Layout::cut(
        &request,
        &paths,
        root,
        &mut parsed,
        6_000,
        (
            &mut pricing,
            &Walking {
                start_row: offset - before,
                ended: true,
                totals: Vec::new(),
            },
        ),
    )
    .expect("cut");
    layout.placed(offset, files.iter().map(|file| file.matches.len()).sum());
    for (index, _) in &mut layout.shown {
        *index += first;
    }
    let priced = pricing
        .priced
        .into_iter()
        .map(|(index, price)| (index + first, price))
        .collect();
    outlined.sort_unstable();
    (layout, priced, outlined)
}

/// A page cut outlines only the files that may decide its page: those of
/// the page a cut with free names reaches, and the row that ends it; never
/// a fixed count of files. Each page is cut from its own row offset with
/// its own files outlined, so a walk by offset reaches every row once, and
/// a replay with the prices the walk learned cuts alike and outlines
/// nothing more.
#[test]
fn page_cuts_outline_only_their_own_pages_files_and_every_call_cuts_alike() {
    let root = tempfile::tempdir().expect("fixture directory");
    let files = (0..100u32)
        .map(|n| TextSearchFile {
            sort_time: None,
            term_counts: Vec::new(),
            path: format!("src/f{n:03}.rs"),
            match_count: 30,
            counted: Default::default(),
            matches: (1..=30).map(|line| hit(line * 4)).collect(),
            source: None,
        })
        .collect::<Vec<_>>();
    let files_of = |layout: &Layout| {
        layout
            .shown
            .iter()
            .map(|(index, _)| *index)
            .collect::<Vec<_>>()
    };
    let (first, _, outlined) = cut_page(root.path(), &files, 0, HashMap::new(), false);
    let (free, _, _) = cut_page(root.path(), &files, 0, HashMap::new(), true);
    let (after_free, _, _) = cut_page(root.path(), &files, free.length, HashMap::new(), true);
    let mut reach = files_of(&free);
    reach.push(after_free.shown[0].0);
    reach.dedup();
    assert_eq!(outlined, reach);
    assert!(outlined.len() < 64, "{outlined:?}");
    assert!(first.more);
    let mut rows = std::collections::BTreeSet::new();
    let (mut offset, mut prices, mut pages) = (0, HashMap::new(), 0);
    loop {
        let (fresh, learned, outlined) = cut_page(root.path(), &files, offset, prices, false);
        assert!(
            files_of(&fresh)
                .iter()
                .all(|index| outlined.contains(index) || learned.contains_key(index)),
            "page {pages} names its own rows exactly"
        );
        let (replayed, _, more) = cut_page(root.path(), &files, offset, learned.clone(), false);
        assert!(more.is_empty(), "page {pages} outlined {more:?}");
        assert_eq!(fresh.shown, replayed.shown, "page {pages}");
        assert_eq!(fresh.offset, offset);
        for (index, range) in fresh.shown {
            for row in range {
                assert!(rows.insert((index, row)), "row {index}:{row} twice");
            }
        }
        pages += 1;
        prices = learned;
        if !fresh.more {
            break;
        }
        offset += fresh.length;
    }
    assert!(pages > 2, "{pages}");
    assert_eq!(rows.len(), 100 * 30);
}

fn query(fields: serde_json::Value) -> LocalSearchQuery {
    let mut value = json_fixture(r#"{"path": ".", "matchString": ["x"]}"#);
    for (key, field) in fields.as_object().expect("fields") {
        value[key] = field.clone();
    }
    serde_json::from_value(value).expect("query")
}

/// Span rows are priced with `column` only while the response keeps
/// it: line rows never carry one, and span rows always do, since equal
/// spans on one line differ only by column (L1-F4: core classes it
/// evidence, not an `extras` detail).
#[test]
fn span_columns_follow_what_the_response_keeps() {
    assert!(!shows_span_columns(&query(serde_json::json!({}))));
    assert!(shows_span_columns(&query(json_fixture(
        r#"{"view": "matchOnly"}"#
    ))));
}

/// A listed file is priced as the entry its view renders, path escapes,
/// non-BMP text and count widths included.
#[test]
fn listed_file_chars_match_the_rendered_entry() {
    use super::super::types::SearchFile;
    for path in [
        "src/a.rs",
        "dir/\"quoted\"\\name\t.rs",
        "naïve/𝄞/日本.ts",
        "",
    ] {
        for (count, terms) in [
            (0, vec![]),
            (9, vec![9, 0]),
            (10, vec![]),
            (4_294_967_295, vec![4_294_967_295, 0, 12]),
        ] {
            let file = TextSearchFile {
                sort_time: None,
                term_counts: terms.clone(),
                path: path.to_owned(),
                match_count: count,
                counted: Default::default(),
                matches: Vec::new(),
                source: None,
            };
            for view in [View::Files, View::CountMatches, View::CountLines] {
                let counted = matches!(view, View::CountMatches | View::CountLines);
                let rendered = SearchFile {
                    sorted_at: None,
                    path: file.path.clone(),
                    declarations: Vec::new(),
                    matches: None,
                    match_keys: Vec::new(),
                    total_occurrences: (view == View::CountMatches).then_some(count),
                    total_matched_lines: (view == View::CountLines).then_some(count),
                    term_counts: (counted && !terms.is_empty()).then(|| terms.clone()),
                    pagination: None,
                    next: None,
                    lines: None,
                };
                assert_eq!(
                    listed_file_chars(&file, view),
                    octocode_engine::json_size::utf16_units(&rendered).expect("size"),
                    "{path:?} {count} {view:?}"
                );
                // As the page publishes it: the entry string the response
                // writes for the row.
                let mut published = vec![serde_json::to_value(&rendered).expect("row")];
                octocode_runtime_base::response::groups::summary_strings(&mut published);
                assert_eq!(
                    super::entries::published_listed_chars(&file, view, &file.path, 0),
                    octocode_engine::json_size::utf16_units(&published[0]).expect("size"),
                    "{path:?} {count} {view:?} published as {}",
                    published[0]
                );
            }
        }
    }
}

/// A page that shows everything still leaves out the first file's rows an
/// earlier page showed.
#[test]
fn a_whole_page_skips_the_rows_an_earlier_page_showed() {
    let files = (0..3u32)
        .map(|n| TextSearchFile {
            sort_time: None,
            term_counts: Vec::new(),
            path: format!("src/f{n}.rs"),
            match_count: 5,
            counted: Default::default(),
            matches: (1..=5).map(|line| hit(line * 3)).collect(),
            source: None,
        })
        .collect::<Vec<_>>();
    let pages = stream_pages(
        &files,
        u32::MAX as usize,
        true,
        usize::MAX,
        StreamCosts {
            file: &|_| 1,
            row: &|_, _| 1,
            name: &|_, _| RowName::None,
            joins: &|_, _| false,
            rows: &|index| files[index].matches.len(),
        },
        None,
        3,
    );
    assert_eq!(pages, vec![vec![(0, 3..5), (1, 0..5), (2, 0..5)]]);
}

#[test]
fn row_chars_with_value_matches_serialized_project_shape() {
    for span_columns in [false, true] {
        for window_start in [None, Some(0), Some(128)] {
            for last_line in [None, Some(10), Some(14)] {
                for value in ["plain", "quote\"slash\\\n", "emoji 🚀 café"] {
                    let matched = TextSearchMatch {
                        deferred: None,
                        line: 10,
                        first_line: 10,
                        last_line,
                        column: 7,
                        byte_offset: 7,
                        match_len: 4,
                        value: value.to_owned(),
                        value_digest: [0; 32],
                        rank: Some(1),
                        window_start,
                    };
                    let (shape, text) = super::super::rows::project_shape(&matched, span_columns);
                    let expected = published_row(&super::super::types::SearchMatch {
                        value: text.to_owned(),
                        ..shape
                    });
                    assert_eq!(
                        row_chars_with_value(&matched, value, span_columns),
                        expected
                    );
                }
            }
        }
    }
}

#[test]
fn single_pass_stream_pages_matches_general_reference() {
    let files = (0..12u32)
        .map(|n| TextSearchFile {
            sort_time: None,
            term_counts: Vec::new(),
            path: format!("src/mod_{n}.rs"),
            match_count: n * 3,
            counted: Default::default(),
            matches: (1..=n * 3).map(|line| hit(line * 2)).collect(),
            source: None,
        })
        .collect::<Vec<_>>();
    for budget in [180usize, 10_000, 90] {
        let fast = stream_pages(
            &files,
            usize::MAX,
            false,
            budget,
            StreamCosts {
                file: &|f| f.path.len() + 20,
                row: &|file, at| file.matches[at].value.len() + 18,
                name: &|_, _| RowName::None,
                joins: &|_, _| false,
                rows: &|index| files[index].matches.len(),
            },
            None,
            1,
        );
        let reference = stream_pages(
            &files,
            usize::MAX - 1,
            false,
            budget,
            StreamCosts {
                file: &|f| f.path.len() + 20,
                row: &|file, at| file.matches[at].value.len() + 18,
                name: &|_, _| RowName::None,
                joins: &|_, _| false,
                rows: &|index| files[index].matches.len(),
            },
            None,
            1,
        );
        assert_eq!(fast, reference);
    }
}

/// A stored scan gives a page one file in several frames: the file's entry is
/// one entry, so the frames hold a page at the same row the whole file does,
/// however long its path is. Charged once per frame, they held it rows
/// early, and the page filled past its budget.
#[test]
fn a_file_given_in_frames_holds_a_page_where_the_whole_file_does() {
    let directory = tempfile::tempdir().expect("workspace");
    let root = directory.path();
    let paths = octocode_runtime_base::test_support::workspace_policy(root);
    let request = query(serde_json::json!({}));
    let file = |rows: std::ops::Range<u32>| TextSearchFile {
        sort_time: None,
        term_counts: Vec::new(),
        path: format!("{}/f.txt", "long".repeat(40)),
        match_count: 400,
        counted: Default::default(),
        matches: rows.map(|line| hit(line + 100)).collect(),
        source: None,
    };
    let budget = 3_000;
    let held_at = |frame: u32| {
        let mut holds = page_holds(&request, &paths, root, budget);
        (0..400 / frame)
            .map(|at| at * frame..(at + 1) * frame)
            .find(|rows| holds(&file(rows.clone()), 0))
            .expect("a page")
            .end
    };
    let whole = (1..400)
        .find(|rows| page_holds(&request, &paths, root, budget)(&file(0..*rows), 0))
        .expect("a page of one frame");
    for frame in [1, 2, 5, 20] {
        let held = held_at(frame);
        assert!(
            (whole..whole + frame).contains(&held),
            "{frame}: {held} of {whole}"
        );
    }
}

#[test]
fn displaying_a_hit_reuses_its_materialized_text() {
    let mut matched = hit(1);
    matched.value = "needle".repeat(4096);
    let original = matched.value.as_ptr();
    let row = project_match(&mut matched, false);
    assert_eq!(row.value.as_ptr(), original);
}
