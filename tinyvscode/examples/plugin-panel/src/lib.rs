//! Example tinyeditor plugin (interface 4): a view in the right panel, a notification with two
//! buttons whose clicks come back to the plugin, and highlighting for `.review` files declared
//! as data in `plugin.toml`.
//!
//! Build: `cargo build --release --target wasm32-unknown-unknown`, then copy `plugin.toml`
//! and `target/wasm32-unknown-unknown/release/plugin_panel.wasm` (as `plugin.wasm`) into
//! `~/.tinyeditor/plugins/panel/`. The interface is described in the `tiny-plugin` crate.

#[link(wasm_import_module = "tiny")]
unsafe extern "C" {
    fn notify(ptr: *const u8, len: usize) -> i64;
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

/// Takes back (and frees) a buffer the host filled through `tiny_alloc`.
///
/// # Safety
/// The pointer and length must come from the host, for a buffer of exactly that length.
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

/// The notification "Panel: Ask for a Review" posts. Its key replaces an earlier one.
const ASK: &str = r#"{"key":"review","title":"Review the change?","body":"The panel plugin asks; your answer comes back to it.","level":"info","buttons":[{"id":"approve","label":"Approve"},{"id":"reject","label":"Reject"}]}"#;

/// # Safety
/// The buffers come from the host through `tiny_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_run(cmd: i32, cmd_len: i32, ctx: i32, ctx_len: i32) -> i64 {
    let (_command, _context) = unsafe { (take(cmd, cmd_len), take(ctx, ctx_len)) };
    let posted = unsafe { notify(ASK.as_ptr(), ASK.len()) } == 1;
    give(if posted {
        "Asked for a review: answer in the notification.".to_owned()
    } else {
        "The notification was not posted.".to_owned()
    })
}

/// # Safety
/// The buffer comes from the host through `tiny_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_view(id: i32, id_len: i32) -> i64 {
    let _id = unsafe { take(id, id_len) };
    give(
        "row\tAsk for a review\tposts a notification\tcommand:panel.ask\n\
         Its buttons come back to this plugin, which answers with a notice.\n"
            .to_owned(),
    )
}

/// A click on a button of the plugin's notification: the context is `key=<key>\nbutton=<id>`.
/// The returned line is shown as a notice.
///
/// # Safety
/// The buffers come from the host through `tiny_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_on(event: i32, event_len: i32, ctx: i32, ctx_len: i32) -> i64 {
    let (_event, context) = unsafe { (take(event, event_len), take(ctx, ctx_len)) };
    let button = context
        .lines()
        .find_map(|line| line.strip_prefix("button="))
        .unwrap_or_default();
    give(match button {
        "approve" => "Review approved".to_owned(),
        "reject" => "Review rejected".to_owned(),
        other => format!("Unknown answer {other}"),
    })
}
