//! The walk joins an item's pages as the tool cut them: a text a window
//! cut, rebuilt byte for byte, under one identity.
use super::*;
use serde_json::json;

const PATH: &str = "src/click/core.py";

/// The read of page `n`: the first page's row, told apart by a field.
fn page_row(n: usize) -> Value {
    json!({"operation":"pullRequest","owner":"pallets","repo":"click","number":3877,"sections":["patches"],"include":[format!("page{n}/**")]})
}

/// One page of the item: its files, and the call to page `next`.
fn page(files: Value, next: Option<usize>) -> Value {
    let mut item = json!({"number": 3877, "files": files});
    if let Some(next) = next {
        item["next"] = json!({"nextPage": {"tool":"ghGetHistoryItem","kind":"continued","input":{"queries":[page_row(next)]}}});
    }
    json!({"owner":"pallets","repo":"click","pullRequests":[item]})
}

/// A window over `total` chars as the tool states it.
fn window(offset: usize, length: usize, total: usize) -> Value {
    json!({"unit":"chars","offset":offset,"length":length,"total":total,"hasMore":offset + length < total})
}

/// `whole` cut by chars at `cuts`: each part and the offset it starts at.
fn parts(whole: &str, cuts: &[usize]) -> Vec<(String, usize)> {
    let chars: Vec<char> = whole.chars().collect();
    let bounds: Vec<usize> = [0]
        .into_iter()
        .chain(cuts.iter().copied())
        .chain([chars.len()])
        .collect();
    bounds
        .windows(2)
        .map(|bound| (chars[bound[0]..bound[1]].iter().collect(), bound[0]))
        .collect()
}

/// The patch's pages: part `n` of the file on page `n + 1`, a whole file
/// before and after.
fn patch_pages(parts: &[(String, usize)], total: usize) -> Vec<Value> {
    let last = parts.len() - 1;
    parts
        .iter()
        .enumerate()
        .map(|(at, (part, offset))| {
            let mut files = vec![json!({"path": PATH, "patch": part,
                "patchPagination": window(*offset, part.chars().count(), total)})];
            if at == 0 {
                files.insert(0, json!({"path":"CHANGES.md","patch":"@@ -1 +1 @@\n+a"}));
            }
            if at == last {
                files.push(json!({"path":"tests/test_options.py","patch":"@@ -5 +5 @@\n+b"}));
            }
            page(Value::Array(files), (at < last).then_some(at + 2))
        })
        .collect()
}

/// Walk `pages` from the first, reading at most `max_chars`, and count the
/// pages read.
fn walk_pages(pages: &[Value], max_chars: usize) -> (Value, usize) {
    let mut read = 1;
    let data = walk(
        pages[0].clone(),
        &page_row(1),
        |next, _| {
            read += 1;
            let at = pages
                .iter()
                .enumerate()
                .skip(1)
                .find(|(n, _)| next["include"] == page_row(n + 1)["include"])
                .map(|(_, page)| page.clone())
                .expect("a page the walk offered");
            Ok(at)
        },
        max_chars,
        &|_| Ok(()),
    )
    .expect("walked");
    (data, read)
}

fn file_rows(data: &Value) -> Vec<Value> {
    data["pullRequests"][0]["files"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// A multi-byte patch with hunk headers, cut anywhere: inside a line, a
/// header, a multi-byte run, or just after a line end.
fn whole_patch() -> String {
    (1..=4)
        .map(|at| format!("@@ -{at}0,0 +{at}0,2 @@ ünï\n+{at} lïne ✓ one\n+{at} line two"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Wherever two windows cut a patch, walking its pages rebuilds it byte
/// for byte, as one row that names its file once and states no window.
#[test]
fn every_cut_of_a_patch_rebuilds_it_byte_identically_under_one_path() {
    let whole = whole_patch();
    let total = whole.chars().count();
    for first in 1..total - 1 {
        for second in (first + 1..total).step_by(7) {
            let pages = patch_pages(&parts(&whole, &[first, second]), total);
            let (data, read) = walk_pages(&pages, usize::MAX);
            assert_eq!(read, pages.len());
            let rows = file_rows(&data);
            let paths: Vec<&str> = rows.iter().filter_map(|row| row["path"].as_str()).collect();
            assert_eq!(
                paths,
                ["CHANGES.md", PATH, "tests/test_options.py"],
                "cuts {first}, {second}"
            );
            assert_eq!(rows[1]["patch"], whole, "cuts {first}, {second}");
            assert!(rows[1].get("patchPagination").is_none(), "{:#}", rows[1]);
        }
    }
}

/// A walk the limit stops inside a cut file holds the parts it read,
/// joined, and states that window: from the start, the chars it holds, and
/// that more is left.
#[test]
fn a_walk_stopped_inside_a_file_states_the_window_it_holds() {
    let whole = whole_patch();
    let total = whole.chars().count();
    let cut = parts(&whole, &[total / 3, 2 * total / 3]);
    let pages = patch_pages(&cut, total);
    let room = serialized_chars(&pages[0]) + serialized_chars(&pages[1]) - 1;
    let (data, read) = walk_pages(&pages, room);
    assert_eq!(read, 2, "{data:#}");
    let row = &file_rows(&data)[1];
    let held = format!("{}{}", cut[0].0, cut[1].0);
    assert_eq!(row["patch"], held);
    assert_eq!(
        row["patchPagination"],
        window(0, held.chars().count(), total)
    );
    assert_eq!(data["next"]["nextPage"]["input"]["queries"][0], page_row(3));
}

/// A later row of the same file that does not start where the held text
/// ends is not its continuation: it stays its own row, nothing joined.
#[test]
fn a_row_that_does_not_continue_the_held_text_stays_its_own() {
    let whole = whole_patch();
    let total = whole.chars().count();
    let cut = parts(&whole, &[10]);
    let mut pages = patch_pages(&cut, total);
    pages[1]["pullRequests"][0]["files"][0]["patchPagination"]["offset"] = json!(11);
    let (data, _) = walk_pages(&pages, usize::MAX);
    let rows = file_rows(&data);
    let core: Vec<&Value> = rows.iter().filter(|row| row["path"] == PATH).collect();
    assert_eq!(core.len(), 2, "{data:#}");
    assert_eq!(core[0]["patch"], cut[0].0);
    assert_eq!(core[1]["patch"], cut[1].0);
}

/// An item's own body cut across pages (its window in `sectionPagination`)
/// and a comment's (beside it, `bodyPagination`) rejoin the same way, and
/// each states the window it now holds.
#[test]
fn cut_bodies_rejoin_and_state_their_windows() {
    let body = "Fixes the parser.\nIt reads ünïcode ✓ now.";
    let comment = "LGTM, but one nït:\nrename the flag.";
    let (body_total, comment_total) = (body.chars().count(), comment.chars().count());
    let (body_cut, comment_cut) = (parts(body, &[7]), parts(comment, &[13]));
    let item = |at: usize, next: Option<usize>| {
        let (text, offset) = &body_cut[at];
        let (said, from) = &comment_cut[at];
        let mut item = json!({
            "number": 3877,
            "body": text,
            "comments": [{"id": "c1", "author": "a", "body": said,
                "bodyPagination": window(*from, said.chars().count(), comment_total)}],
            "sectionPagination": {"body": window(*offset, text.chars().count(), body_total)}
        });
        if let Some(next) = next {
            item["next"] = json!({"nextPage": {"tool":"ghGetHistoryItem","kind":"continued","input":{"queries":[page_row(next)]}}});
        }
        json!({"pullRequests":[item]})
    };
    let pages = [item(0, Some(2)), item(1, None)];
    let (data, _) = walk_pages(&pages, usize::MAX);
    let item = &data["pullRequests"][0];
    assert_eq!(item["body"], body);
    assert_eq!(
        item["sectionPagination"]["body"],
        window(0, body_total, body_total)
    );
    assert_eq!(item["comments"].as_array().map(Vec::len), Some(1));
    assert_eq!(item["comments"][0]["body"], comment);
    assert_eq!(item["comments"][0]["id"], "c1");
    assert!(
        item["comments"][0].get("bodyPagination").is_none(),
        "{item:#}"
    );
}

/// A pull request's changed files as ghGetHistoryItem pages them: one
/// patch stream (every file's patch in order), read in windows of `width`
/// chars from a stream `offset`, each cut anywhere (inside a line, a
/// header, or a one-line minified file), a file's part stating its own
/// window, and the next window's call at the stream offset it ends at.
struct Stream {
    files: Vec<(String, String)>,
    width: usize,
    /// Replies that read a hunk whole past the budget.
    whole_reads: std::cell::Cell<usize>,
    /// Published as the tool publishes a page: a file whose own window is
    /// the stream's (the file is the whole stream) states none beside it,
    /// and no window states `hasMore`.
    published: bool,
}

const STREAM_PR: &str = r#"{"operation":"pullRequest","owner":"geneweb","repo":"geneweb","number":3141,"sections":["patches"]}"#;

impl Stream {
    fn total(&self) -> usize {
        self.files
            .iter()
            .map(|(_, patch)| patch.chars().count())
            .sum()
    }

    fn page(&self, offset: usize) -> Value {
        let total = self.total();
        let end = (offset + self.width).min(total);
        let mut rows = Vec::new();
        let mut start = 0;
        for (path, patch) in &self.files {
            let length = patch.chars().count();
            let (from, to) = (offset.max(start), end.min(start + length));
            if length == 0 && offset == 0 {
                // A file with no patch text (a binary) is listed on the
                // first window only, in file order, as metadata.
                rows.push(json!({"path": path}));
            }
            if from < to {
                let part: String = patch.chars().skip(from - start).take(to - from).collect();
                let mut row = json!({"path": path, "patch": part});
                if to - from < length {
                    row["patchPagination"] = window(from - start, to - from, length);
                }
                rows.push(row);
            }
            start += length;
        }
        let stream = window(offset, end - offset, total);
        if self.published {
            for row in &mut rows {
                if let Some(fields) = row.as_object_mut() {
                    if fields.get("patchPagination") == Some(&stream) {
                        fields.shift_remove("patchPagination");
                    }
                    if let Some(Value::Object(own)) = fields.get_mut("patchPagination") {
                        own.shift_remove("hasMore");
                    }
                }
            }
        }
        let mut stream = stream;
        if self.published
            && let Some(fields) = stream.as_object_mut()
        {
            fields.shift_remove("hasMore");
        }
        let mut item = json!({"number": 3141, "files": rows,
            "sectionPagination": {"patches": stream}});
        if end < total {
            let mut query: Value = serde_json::from_str(STREAM_PR).expect("row");
            query["offset"] = json!(end);
            item["next"] = json!({"nextPage": {"tool":"ghGetHistoryItem","kind":"continued","input":{"queries":[query]}}});
        }
        json!({"owner":"geneweb","repo":"geneweb","pullRequests":[item]})
    }

    /// Every hunk of every file, as a judged hunk row states it.
    fn hunks(&self) -> Vec<(String, String)> {
        self.files
            .iter()
            .filter(|(_, patch)| !patch.is_empty())
            .flat_map(|(path, patch)| {
                hunk_rows(&json!({"path": path, "patch": patch}))
                    .expect("hunks")
                    .into_iter()
                    .map(|row| {
                        (
                            path.clone(),
                            row["patch"].as_str().unwrap_or_default().to_owned(),
                        )
                    })
            })
            .collect()
    }

    /// One reply: the walk from stream `offset`, its hunks, and the stream
    /// offset its `next` reads on from.
    fn reply(&self, offset: usize, max_chars: usize, admits: Admits<'_>) -> (Value, Option<usize>) {
        let row: Value = serde_json::from_str(STREAM_PR).expect("row");
        let mut data = walk(
            self.page(offset),
            &row,
            |public, progress| {
                assert!(public.get("offset").is_none(), "offset rides the progress");
                let at = progress["offset"].as_u64().expect("an offset") as usize;
                Ok(self.page(at))
            },
            max_chars,
            admits,
        )
        .expect("walked");
        split_hunks(&mut data);
        let next = data["next"]["nextPage"]["input"]["queries"][0]["offset"]
            .as_u64()
            .map(|at| at as usize);
        (data, next)
    }

    /// Every reply from the first to the one with no `next`: the hunk rows
    /// each judged, by path and patch.
    fn replies(&self, max_chars: usize, admits: Admits<'_>) -> Vec<Vec<(String, String)>> {
        let (mut offset, mut replies) = (Some(0), Vec::new());
        while let Some(at) = offset {
            assert!(replies.len() <= self.total(), "the replies move on");
            let (data, next) = self.reply(at, max_chars, admits);
            if let Some(next) = next {
                assert!(
                    data["warnings"]
                        .to_string()
                        .contains("top-level `next` reads on from the first hunk not judged"),
                    "the stop names the reply's continuation: {data:#}"
                );
                assert!(
                    next > at,
                    "a reply moves the stream on: {at} -> {next}: {data:#}"
                );
            }
            if data["warnings"].to_string().contains("it was read whole") {
                let held = file_rows_of(&data)
                    .iter()
                    .filter(|row| row["patch"].as_str().is_some_and(|patch| !patch.is_empty()))
                    .count();
                self.whole_reads.set(self.whole_reads.get() + 1);
                assert_eq!(
                    held, 1,
                    "a hunk read whole past the budget is judged alone: {data:#}"
                );
            }
            replies.push(
                file_rows_of(&data)
                    .iter()
                    .filter(|row| row["patch"].as_str().is_some_and(|patch| !patch.is_empty()))
                    .map(|row| {
                        (
                            row["path"].as_str().unwrap_or_default().to_owned(),
                            row["patch"].as_str().unwrap_or_default().to_owned(),
                        )
                    })
                    .collect(),
            );
            offset = next;
        }
        replies
    }
}

fn file_rows_of(data: &Value) -> Vec<Value> {
    data["pullRequests"][0]["files"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// geneweb/geneweb#3141's shape: small multi-hunk files around minified
/// files whose one hunk is one line thousands of chars long, and files
/// with no patch text the first window lists after the file it cuts (as
/// nodejs/node#67070's first page lists them after `deps/crates/Cargo.lock`).
fn geneweb_3141() -> Stream {
    let numbered = |at: usize, text: &str| {
        (0..3)
            .map(|line| format!("\n{} +{text} ünï ✓ {line}", at + line))
            .collect::<String>()
    };
    let multi = |path: &str, starts: &[usize]| {
        let patch = starts
            .iter()
            .map(|at| format!("@@ -{at},2 +{at},3 @@ {path}{}", numbered(*at, path)))
            .collect::<Vec<_>>()
            .join("\n");
        (path.to_owned(), patch)
    };
    let minified = |path: &str, length: usize| {
        let body: String = "function e(t){return t+L.t}✓"
            .chars()
            .cycle()
            .take(length)
            .collect();
        (
            path.to_owned(),
            format!("@@ -1 +0,0 @@\n1 -{body}\n\\ No newline at end of file"),
        )
    };
    Stream {
        files: vec![
            multi("CLAUDE.md", &[182]),
            ("assets/logo.png".to_owned(), String::new()),
            multi("Makefile", &[1, 40]),
            ("assets/tree.png".to_owned(), String::new()),
            multi("hd/etc/js.txt", &[68, 101, 330, 600, 840]),
            minified("hd/etc/js/fanchart.min.js", 900),
            multi("hd/etc/js/fanchart.js", &[72]),
            minified("hd/etc/js/notes_upd_gallery.min.js", 700),
            multi("hd/etc/notes_upd_gallery.txt", &[335, 360]),
            multi("lib/permalink.ml", &[142]),
        ],
        width: 97,
        whole_reads: std::cell::Cell::new(0),
        published: false,
    }
}

/// Wherever the row's budget stops the walk, each reply judges whole
/// hunks: walking every reply judges every hunk exactly once, whole, and
/// no reply splits a hunk with the next. A hunk alone past the budget is
/// read whole (the judge then refuses or splits it as an oversized unit).
#[test]
fn budget_stops_never_split_a_hunk_across_replies() {
    let stream = geneweb_3141();
    let hunks = stream.hunks();
    let split = |data: &Value| {
        let mut data = data.clone();
        split_hunks(&mut data);
        data
    };
    for (width, published) in [29, 97, 251]
        .into_iter()
        .flat_map(|w| [(w, false), (w, true)])
    {
        let stream = Stream {
            width,
            published,
            ..geneweb_3141()
        };
        for bound in 1..=hunks.len() {
            let by_units = move |data: &Value| {
                let rows = file_rows_of(&split(data)).len();
                if rows <= bound {
                    Ok(())
                } else {
                    Err(format!("{bound} hunks"))
                }
            };
            let replies = stream.replies(usize::MAX, &by_units);
            assert_eq!(
                replies.concat(),
                hunks,
                "width {width}, bound {bound} hunks"
            );
        }
        for chars in (40..2_000).step_by(83) {
            let by_chars = move |data: &Value| {
                let held: usize = file_rows_of(data)
                    .iter()
                    .map(|row| row["patch"].as_str().unwrap_or_default().chars().count())
                    .sum();
                if held <= chars {
                    Ok(())
                } else {
                    Err(format!("{chars} chars"))
                }
            };
            let replies = stream.replies(usize::MAX, &by_chars);
            assert_eq!(
                replies.concat(),
                hunks,
                "width {width}, bound {chars} chars"
            );
        }
        assert!(
            stream.whole_reads.get() > 0,
            "width {width}: a hunk past the budget is read whole"
        );
    }
}

/// The capture limit stops the walk at a hunk too: every reply judges
/// whole hunks while the limit holds the largest one.
#[test]
fn capture_limit_stops_never_split_a_hunk_across_replies() {
    let stream = geneweb_3141();
    let hunks = stream.hunks();
    let page = serialized_chars(&stream.page(0));
    let largest = hunks
        .iter()
        .map(|(_, patch)| patch.chars().count())
        .max()
        .unwrap_or(0);
    let room = (largest / stream.width + 3) * page;
    let mut stopped = 0;
    for max_chars in (room..room * 4).step_by(page / 2) {
        let replies = stream.replies(max_chars, &|_| Ok(()));
        assert_eq!(replies.concat(), hunks, "capture limit {max_chars}");
        stopped += usize::from(replies.len() > 1);
    }
    assert!(stopped > 0, "the limit stops some walks");
}

/// nodejs/node#67070 with `include` narrowed to one lock file: listed
/// beside rows with no patch text (renames, binaries), the one file with a
/// patch is the whole patch stream, so the tool states its cut only on the
/// item (`sectionPagination.patches`), never beside the file. Wherever the
/// budget or the capture limit stops the walk, every hunk is judged once,
/// whole, keyed by its line.
fn one_lock_file(width: usize) -> Stream {
    let patch = (0..43)
        .map(|at| {
            let start = 10 + at * 31;
            let lines = (0..4)
                .map(|line| format!("\n{} +\"icu_{at}_{line} ünï ✓\",", start + line))
                .collect::<String>();
            format!("@@ -{start},4 +{start},4 @@ [[package]]{lines}")
        })
        .collect::<Vec<_>>()
        .join("\n");
    Stream {
        files: vec![
            (
                "deps/crates/vendor/diplomat-v0_15/Cargo.lock".to_owned(),
                String::new(),
            ),
            (
                "deps/crates/vendor/icu_calendar-v2/Cargo.lock".to_owned(),
                patch,
            ),
            (
                "deps/crates/vendor/synstructure-v0_14/Cargo.lock".to_owned(),
                String::new(),
            ),
        ],
        width,
        whole_reads: std::cell::Cell::new(0),
        published: true,
    }
}

#[test]
fn a_file_that_is_the_whole_patch_stream_is_judged_hunk_by_hunk_once() {
    let probe = one_lock_file(97);
    let hunks = probe.hunks();
    assert_eq!(hunks.len(), 43);
    for width in [29, 97, 251, 1_000] {
        let stream = one_lock_file(width);
        // Read through to the end (no bound), then stopped by the budget
        // anywhere.
        for bound in [usize::MAX, 1, 2, 5, 13, 42] {
            let by_units = move |data: &Value| {
                let mut data = data.clone();
                split_hunks(&mut data);
                if file_rows_of(&data).len() <= bound {
                    Ok(())
                } else {
                    Err(format!("{bound} hunks"))
                }
            };
            let replies = stream.replies(usize::MAX, &by_units);
            assert_eq!(replies.concat(), hunks, "width {width}, bound {bound}");
        }
        let (data, next) = stream.reply(0, usize::MAX, &|_| Ok(()));
        assert_eq!(next, None, "width {width}: read to the end");
        let rows = file_rows_of(&data);
        let lines: Vec<u64> = rows.iter().filter_map(|row| row["line"].as_u64()).collect();
        let texts = rows
            .iter()
            .filter(|row| row["patch"].as_str().is_some_and(|patch| !patch.is_empty()))
            .count();
        assert_eq!(lines.len(), texts, "every hunk keyed by its line: {data:#}");
        assert_eq!(lines.len(), 43, "width {width}");
    }
}

/// The capture limit stops the same walk at hunk edges too.
#[test]
fn a_whole_stream_file_stopped_by_the_capture_limit_splits_no_hunk() {
    let stream = one_lock_file(97);
    let hunks = stream.hunks();
    let page = serialized_chars(&stream.page(0));
    let mut stopped = 0;
    for max_chars in (page * 2..page * 8).step_by(page / 3) {
        let replies = stream.replies(max_chars, &|_| Ok(()));
        assert_eq!(replies.concat(), hunks, "capture limit {max_chars}");
        stopped += usize::from(replies.len() > 1);
    }
    assert!(stopped > 0, "the limit stops some walks");
}
