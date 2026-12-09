//! Example tinyeditor plugin (interface 3): lists the TODO and FIXME lines of the files you
//! have changed, in a side-bar view, a status-bar item and a report; and adds two entries to
//! the editor's right-click menu: the TODO lines of that file, and sorting the selected lines.
//!
//! Build: `cargo build --release --target wasm32-unknown-unknown`, then copy `plugin.toml`
//! and `target/wasm32-unknown-unknown/release/plugin_todo.wasm` (as `plugin.wasm`) into
//! `~/.tinyeditor/plugins/todo/`. The interface is described in the `tiny-plugin` crate.

#[link(wasm_import_module = "tiny")]
unsafe extern "C" {
    fn changes() -> i64;
    fn read_file(ptr: *const u8, len: usize) -> i64;
    fn selection() -> i64;
    fn storage_get(ptr: *const u8, len: usize) -> i64;
    fn storage_set(key: *const u8, key_len: usize, value: *const u8, value_len: usize) -> i32;
}

thread_local! {
    /// The reply of the latest export call. The host copies it as soon as the call returns, and
    /// the next call replaces it, so one buffer is reused instead of one leaked per call.
    static REPLY: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Packs `text` for the host as `(ptr << 32) | len`. The bytes stay in [`REPLY`], valid until
/// the next export call.
fn give(text: String) -> i64 {
    REPLY.with_borrow_mut(|reply| {
        *reply = text.into_bytes();
        ((reply.as_ptr() as i64) << 32) | reply.len() as i64
    })
}

/// Takes ownership of a buffer the host filled: one it got from `tiny_alloc`, passed as
/// pointer and length or packed into an `i64` (negative: the host had nothing to give).
///
/// # Safety
/// The pointer and length must come from the host, for a buffer of exactly that length.
unsafe fn take(ptr: usize, len: usize) -> Vec<u8> {
    let raw = std::ptr::slice_from_raw_parts_mut(ptr as *mut u8, len);
    unsafe { Box::from_raw(raw) }.into_vec()
}

fn unpack(packed: i64) -> Option<Vec<u8>> {
    if packed < 0 {
        return None;
    }
    let packed = packed as u64;
    // SAFETY: a non-negative value from a host function is a buffer from `tiny_alloc`.
    Some(unsafe { take((packed >> 32) as usize, packed as u32 as usize) })
}

/// A zeroed input buffer of exactly `len` bytes for the host to fill. The export that receives
/// it takes it back (`take`), which frees it.
#[unsafe(no_mangle)]
pub extern "C" fn tiny_alloc(len: i32) -> i32 {
    Box::into_raw(vec![0u8; len.max(0) as usize].into_boxed_slice()).cast::<u8>() as i32
}

struct Todo {
    path: String,
    line: usize,
    text: String,
}

/// The TODO and FIXME lines of every changed file that still exists and is text.
fn todos() -> Vec<Todo> {
    let listing = unpack(unsafe { changes() }).unwrap_or_default();
    let listing = String::from_utf8_lossy(&listing);
    let mut paths: Vec<&str> = listing
        .lines()
        .filter_map(|line| line.splitn(3, '\t').nth(2))
        .collect();
    paths.sort_unstable();
    paths.dedup();
    paths.into_iter().flat_map(todos_in).collect()
}

/// The TODO and FIXME lines of one file of the workspace.
fn todos_in(path: &str) -> Vec<Todo> {
    let Some(bytes) = unpack(unsafe { read_file(path.as_ptr(), path.len()) }) else {
        return Vec::new();
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Vec::new();
    };
    text.lines()
        .enumerate()
        .filter(|(_, line)| line.contains("TODO") || line.contains("FIXME"))
        .map(|(index, line)| Todo {
            path: path.to_owned(),
            line: index + 1,
            text: line.trim().replace('\t', " "),
        })
        .collect()
}

/// The value of `key=` in the context the host passed.
fn context_value<'a>(context: &'a str, key: &str) -> Option<&'a str> {
    context
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
}

/// The count seen by the last report, kept in the plugin's storage.
fn last_count() -> Option<usize> {
    let key = "count";
    let stored = unpack(unsafe { storage_get(key.as_ptr(), key.len()) })?;
    String::from_utf8(stored).ok()?.parse().ok()
}

fn remember(count: usize) {
    let (key, value) = ("count", count.to_string());
    unsafe { storage_set(key.as_ptr(), key.len(), value.as_ptr(), value.len()) };
}

/// # Safety
/// The host passes pointers and lengths of buffers it got from `tiny_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_view(id: i32, id_len: i32) -> i64 {
    let id = unsafe { take(id as usize, id_len as usize) };
    let found = todos();
    give(match id.as_slice() {
        b"todo.count" => format!("{} TODO", found.len()),
        _ if found.is_empty() => "No TODO or FIXME in the files you changed.".to_owned(),
        _ => found
            .iter()
            .map(|todo| {
                format!(
                    "row\t{}\t{}:{}\topen:{}:{}\n",
                    todo.text, todo.path, todo.line, todo.path, todo.line
                )
            })
            .collect(),
    })
}

/// The manifest listens to `status-changed`: the app reads the view and the status item
/// again after it, so there is nothing to compute here and nothing to say.
///
/// # Safety
/// See [`tiny_view`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_on(event: i32, event_len: i32, ctx: i32, ctx_len: i32) -> i64 {
    // Both buffers are the plugin's to free.
    drop(unsafe { take(event as usize, event_len as usize) });
    drop(unsafe { take(ctx as usize, ctx_len as usize) });
    give(String::new())
}

/// # Safety
/// See [`tiny_view`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_run(cmd: i32, cmd_len: i32, ctx: i32, ctx_len: i32) -> i64 {
    // Both buffers are the plugin's to free.
    let command = unsafe { take(cmd as usize, cmd_len as usize) };
    let context = unsafe { take(ctx as usize, ctx_len as usize) };
    let context = String::from_utf8_lossy(&context);
    match command.as_slice() {
        // From the editor's menu: the context names the file and the line.
        b"todo.here" => {
            let path = context_value(&context, "path").unwrap_or_default();
            let line = context_value(&context, "line").unwrap_or("?");
            let place = context_value(&context, "where").unwrap_or("?");
            let mut report = format!("TODO lines of {path} (menu: {place}, line {line})\n\n");
            for todo in todos_in(path) {
                report.push_str(&format!("{}:{}  {}\n", todo.path, todo.line, todo.text));
            }
            return give(report);
        }
        // The selected text is not in the context: it can span lines.
        b"todo.sort" => {
            let selected = unpack(unsafe { selection() }).unwrap_or_default();
            let selected = String::from_utf8_lossy(&selected);
            let mut lines: Vec<&str> = selected.lines().collect();
            lines.sort_unstable();
            let mut sorted = lines.join("\n");
            if selected.ends_with('\n') {
                sorted.push('\n');
            }
            return give(sorted);
        }
        _ => {}
    }
    let found = todos();
    let mut report = format!("{} TODO or FIXME in changed files", found.len());
    if let Some(before) = last_count() {
        report.push_str(&format!(" (last report: {before})"));
    }
    report.push_str("\n\n");
    for todo in &found {
        report.push_str(&format!("{}:{}  {}\n", todo.path, todo.line, todo.text));
    }
    remember(found.len());
    give(report)
}
