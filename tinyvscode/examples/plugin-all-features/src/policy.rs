//! Pure hook: profile filters select write/edit; each invocation has fresh memory.
use std::cell::RefCell;

thread_local! {
    static REPLY: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: i32) -> i32 {
    Box::into_raw(vec![0u8; len.max(0) as usize].into_boxed_slice()).cast::<u8>() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn eval(ptr: i32, len: i32) -> i64 {
    let input = std::ptr::slice_from_raw_parts_mut(ptr as usize as *mut u8, len.max(0) as usize);
    drop(unsafe { Box::from_raw(input) });
    REPLY.with_borrow_mut(|reply| {
        *reply = br#"{"decision":"deny","message":"Feature Lab test policy blocks this tool."}"#
            .to_vec();
        ((reply.as_ptr() as i64) << 32) | reply.len() as i64
    })
}
