//! What a later page of a read that pages a line in bytes takes in of its
//! source: the bytes around the page, wherever in the read it sits.
use super::super::proven::{CHECKPOINT_BYTES, READ_BYTES};
use super::*;
use octocode_contract_types::ReadProgressUnit;

const CHECKPOINT: usize = CHECKPOINT_BYTES as usize;

/// `bytes` of rows counted on from `from`, no two alike.
fn rows(from: &mut usize, bytes: usize) -> String {
    let mut out = String::new();
    while out.len() < bytes {
        out.push_str(&format!("row {:08} of plain padding text\n", *from));
        *from += 1;
    }
    out
}

/// One line of at least `bytes`, no two stretches alike, its newline included.
fn long_line(bytes: usize) -> String {
    let mut out: String = (0..bytes / 9).map(|at| format!("{at:08};")).collect();
    out.push('\n');
    out
}

/// What redactions leave of `text`, as a read of its file serves it.
fn sealed(file: &tempfile::NamedTempFile, text: &str) -> String {
    octocode_tools_shared::source_view::prepare::sealed_view(
        text.as_bytes(),
        file.path(),
        &octocode_runtime_base::security::ContentSecurity::with_limits(LIMITS),
    )
    .expect("sealed")
    .text
    .into_owned()
}

/// One page of a walk: the source bytes it took, its wire `pagination` and
/// whether its next call counts bytes.
struct Page {
    read: usize,
    window: serde_json::Value,
    in_bytes: bool,
}

/// `count` pages of `read` from its line `skip` on, with their joined text.
fn pages_from(
    file: &tempfile::NamedTempFile,
    read: &serde_json::Value,
    skip: usize,
    count: usize,
) -> (Vec<Page>, String) {
    let mut read = read.clone();
    read["readProgress"] = serde_json::json!({"unit": "lines", "offset": skip});
    let (mut next, mut pages, mut shown) = (query(read), Vec::new(), String::new());
    while pages.len() < count {
        let before = source_bytes_read();
        let page = fetch(file, &next, None);
        let read = source_bytes_read() - before;
        assert_eq!(page.status, ReadStatus::Success, "{page:?}");
        let window = serde_json::to_value(&page).expect("row")["pagination"].clone();
        shown.push_str(page.content.as_deref().unwrap_or_default());
        pages.push(Page {
            read,
            window,
            in_bytes: local_fetch_query::unit(&next) == ReadProgressUnit::Bytes,
        });
        let Some(call) = page.next.and_then(|next| next.continue_window) else {
            break;
        };
        next = call.query;
    }
    (pages, shown)
}

/// The pages of `read` (`first..=last` of the `sealed` lines) from its line
/// `at` on are the served text once, in the selection's coordinates, and every
/// page past the first takes at most `bound` source bytes.
fn costs_at_most(
    file: &tempfile::NamedTempFile,
    sealed: &str,
    (read, first, last): (&serde_json::Value, usize, usize),
    at: usize,
    (count, bound): (usize, usize),
) {
    let lines: Vec<&str> = sealed.split_inclusive('\n').collect();
    let selected: usize = lines[first - 1..last].iter().map(|line| line.len()).sum();
    let skipped: usize = lines[first - 1..at - 1].iter().map(|line| line.len()).sum();
    let (pages, shown) = pages_from(file, read, at - first, count);
    let told = format!("{read} from line {at}");
    assert!(
        pages.iter().filter(|page| page.in_bytes).count() > 2,
        "{told}: pages inside the long line"
    );
    let rest: String = lines[at - 1..last].concat();
    assert!(
        rest.starts_with(&shown) && !shown.is_empty(),
        "{told}: the served text, once and in order"
    );
    let mut end = skipped as u64;
    for page in &pages {
        assert_eq!(page.window["unit"], "bytes", "{told}");
        assert_eq!(page.window["total"], selected as u64, "{told}");
        assert_eq!(page.window["offset"], end, "{told}: contiguous");
        end += page.window["length"].as_u64().expect("a length");
    }
    assert_eq!(end, (skipped + shown.len()) as u64, "{told}");
    for (index, page) in pages.iter().enumerate().skip(1) {
        assert!(
            page.read <= bound,
            "{told}: page {} took {} source bytes of at most {bound}: {}",
            index + 1,
            page.read,
            page.window
        );
    }
}

/// A byte page deep in a wide read reads from the checkpoint before its own
/// bytes to the one after them: neither the lines of the read before them
/// nor those after them. The read's redactions and key lines before the page
/// still count in its offset.
#[test]
fn a_page_deep_in_a_wide_read_reads_only_around_itself() {
    let mut row = 1;
    let mut text = rows(&mut row, CHECKPOINT + CHECKPOINT / 2);
    text.push_str(&format!("Cookie: {}\n", "JSESSIONID=v; ".repeat(20)));
    text.push_str(&rows(&mut row, CHECKPOINT));
    text.push_str("-----BEGIN RSA PRIVATE KEY-----\n");
    text.push_str(&"MIIEpAIBAAKCAQEA7bq9ZxkT2mVhYw3Lr8sNfQ0uJcXe\n".repeat(20));
    text.push_str("-----END RSA PRIVATE KEY-----\n");
    text.push_str(&rows(&mut row, CHECKPOINT + CHECKPOINT / 2));
    let long = text.lines().count() + 1;
    let mut secret = long_line(120_000);
    secret.insert_str(
        70_000,
        &format!(
            "h=\"Authorization: Bearer {}\";",
            "aZ3kQ9xV7mP2wR5t".repeat(40)
        ),
    );
    text.push_str(&secret);
    text.push_str(&rows(&mut row, 4 * CHECKPOINT));
    let file = temp(text.as_bytes());
    octocode_engine::stamp::settle_written_so_far();
    let sealed = sealed(&file, &text);
    let shown = |text: &str| text.lines().nth(long - 1).map(str::len);
    assert!(shown(&sealed) < shown(&text), "a redaction inside the line");
    assert!(
        !sealed.contains("JSESSIONID=v;") && !sealed.contains("MIIEpAIB"),
        "redactions before it"
    );
    let total = text.lines().count();
    // The pass: every page after it is a later page of a settled file.
    let path = file.path();
    fetch(&file, &query(serde_json::json!({"path": path})), None);
    // A checkpoint stands at the first line start past its spacing.
    let gap = CHECKPOINT + text.lines().map(str::len).max().unwrap_or_default();
    let bound = 2 * gap + BYTE_WINDOW_BYTES + 2 * READ_BYTES;
    assert!(
        text.len() > 2 * bound,
        "the bound tells a whole read from a page"
    );
    for (read, first, last) in [
        (serde_json::json!({"path": path}), 1, total),
        (
            serde_json::json!({"path": path, "ranges": [{"startLine": 2}]}),
            2,
            total,
        ),
        (
            serde_json::json!({"path": path, "ranges": [{"startLine": 3, "endLine": total - 1}]}),
            3,
            total - 1,
        ),
    ] {
        costs_at_most(&file, &sealed, (&read, first, last), long - 2, (14, bound));
    }
}

/// A page inside a line of many checkpoints reads from the nearest place
/// inside it, whether the line is all the read or follows and precedes
/// others.
#[test]
fn a_page_inside_a_huge_line_of_a_wider_read_reads_only_around_itself() {
    let tail: String = rows(&mut 1, CHECKPOINT / 4);
    for tail in ["", tail.as_str()] {
        let text = format!("head\n{}{tail}", long_line(6 * CHECKPOINT));
        let file = temp(text.as_bytes());
        octocode_engine::stamp::settle_written_so_far();
        let sealed = sealed(&file, &text);
        let total = text.lines().count();
        let path = file.path();
        fetch(&file, &query(serde_json::json!({"path": path})), None);
        let bound = CHECKPOINT + BYTE_WINDOW_BYTES + 2 * READ_BYTES;
        for (read, first) in [
            (serde_json::json!({"path": path}), 1),
            (
                serde_json::json!({"path": path, "ranges": [{"startLine": 2, "endLine": total}]}),
                2,
            ),
        ] {
            costs_at_most(&file, &sealed, (&read, first, total), 2, (12, bound));
        }
    }
}
