//! Example tinyvscode plugin: summarizes the changes of the open repository.
//!
//! Build: `cargo build --release --target wasm32-unknown-unknown`, then copy
//! `target/wasm32-unknown-unknown/release/plugin_summary.wasm` to
//! `~/.tinyeditor/plugins/summary/plugin.wasm` beside `plugin.toml`.
//! The ABI is described in the `tiny-plugin` crate.

use std::collections::BTreeMap;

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

/// Takes back (and frees) a buffer the host filled through `tiny_alloc`.
///
/// # Safety
/// The host passes a pointer and length it got from `tiny_alloc` and filled with UTF-8.
unsafe fn take(ptr: i32, len: i32) -> String {
    let raw = std::ptr::slice_from_raw_parts_mut(ptr as usize as *mut u8, len as usize);
    String::from_utf8_lossy(&unsafe { Box::from_raw(raw) }).into_owned()
}

/// A zeroed input buffer of exactly `len` bytes for the host to fill. The export that receives
/// it takes it back (`take`), which frees it.
#[unsafe(no_mangle)]
pub extern "C" fn tiny_alloc(len: i32) -> i32 {
    Box::into_raw(vec![0u8; len.max(0) as usize].into_boxed_slice()).cast::<u8>() as i32
}

/// # Safety
/// See [`take`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_run(cmd: i32, cmd_len: i32, ctx: i32, ctx_len: i32) -> i64 {
    let (command, context) = unsafe { (take(cmd, cmd_len), take(ctx, ctx_len)) };
    give(match command.as_str() {
        "summary" => summary(&context),
        "checklist" => checklist(&context),
        other => format!("Unknown command: {other}"),
    })
}

fn field<'a>(context: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
    context.lines().filter_map(move |line| {
        line.split_once('=')
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| v)
    })
}

fn summary(context: &str) -> String {
    let mut out = String::new();
    if let Some(branch) = field(context, "branch").next() {
        out.push_str(&format!("Branch: {branch}\n\n"));
    }
    for (title, key) in [("Staged", "staged"), ("Not staged", "changed")] {
        let mut by_type: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for path in field(context, key) {
            let name = path.rsplit('/').next().unwrap_or(path);
            let kind = name
                .rsplit_once('.')
                .map_or("(no extension)", |(_, ext)| ext);
            by_type.entry(kind).or_default().push(path);
        }
        let total: usize = by_type.values().map(Vec::len).sum();
        out.push_str(&format!("{title}: {total} file(s)\n"));
        for (kind, paths) in by_type {
            out.push_str(&format!("  .{kind}: {}\n", paths.len()));
            for path in paths {
                out.push_str(&format!("      {path}\n"));
            }
        }
        out.push('\n');
    }
    out
}

fn checklist(context: &str) -> String {
    let staged = field(context, "staged").count();
    let unstaged = field(context, "changed").count();
    let mark = |ok: bool| if ok { "[x]" } else { "[ ]" };
    format!(
        "Commit checklist\n\n{} Something is staged ({staged} file(s))\n{} Nothing left unstaged ({unstaged} file(s))\n",
        mark(staged > 0),
        mark(unstaged == 0),
    )
}
