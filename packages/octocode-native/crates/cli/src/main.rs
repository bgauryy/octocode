mod cli;

use std::ffi::c_void;

// One allocator on every target: mimalloc's per-thread heaps serve the
// parallel tool workers without the lock contention of glibc malloc, keep
// glibc's per-thread arenas from holding freed memory, and match what the
// musl, macOS and Windows builds already ran.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> std::process::ExitCode {
    // SAFETY: first statement of `main`: no thread has started and no
    // tree-sitter object exists yet, as `set_allocator` requires.
    unsafe { route_tree_sitter_to_mimalloc() };
    octocode_engine::memory::on_release(collect_free_pages);
    octocode_engine::memory::on_footprint(octocode_engine::process::own_memory_bytes);
    // The secret scan's search caches, kept between scans, count against the
    // memory budget the memos share.
    octocode_security::on_kept_caches(octocode_security::KeptBytes {
        admit: octocode_engine::memory::keep_bytes,
        release: octocode_engine::memory::unkeep_bytes,
    });
    octocode_engine::process::raise_open_file_limit();
    // Current-thread reactor, built after the allocator routing above; tool
    // work runs on its blocking pool, whose idle threads leave after tokio's
    // 10 s: a call after a longer pause measured no faster on a kept thread,
    // and each kept thread holds about 1 MiB.
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("octocode-mcp: cannot start its runtime: {error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    runtime.block_on(async {
        match cli::parse::parse_args() {
            Ok(args) => std::process::ExitCode::from(cli::dispatch::run(args).await),
            Err(code) => std::process::ExitCode::from(code),
        }
    })
}

/// Parse trees, queries and parser stacks are tree-sitter's C allocations:
/// the bulk of a structural search's memory. Routed through mimalloc they
/// share the Rust heap's per-thread caches and return to the system with it
/// ([`collect_free_pages`]) instead of staying in the system allocator.
///
/// # Safety
///
/// Call before any tree-sitter API and before a second thread starts.
unsafe fn route_tree_sitter_to_mimalloc() {
    // SAFETY: one allocator family; the wrappers never return null for a
    // non-zero size (they abort, as tree-sitter's own default does) and
    // mimalloc aligns as `malloc` does; the caller runs this first.
    unsafe {
        tree_sitter::set_allocator(Some(tree_sitter::Allocator {
            malloc: ts_malloc,
            calloc: ts_calloc,
            realloc: ts_realloc,
            free: libmimalloc_sys::mi_free,
        }));
    }
}

/// tree-sitter dereferences what its allocator returns: out of memory ends
/// the process, as its default allocator and Rust's global one do.
fn allocated(pointer: *mut c_void, size: usize) -> *mut c_void {
    if pointer.is_null() && size != 0 {
        std::process::abort();
    }
    pointer
}

unsafe extern "C" fn ts_malloc(size: usize) -> *mut c_void {
    // SAFETY: `mi_malloc` takes any size.
    allocated(unsafe { libmimalloc_sys::mi_malloc(size) }, size)
}

unsafe extern "C" fn ts_calloc(count: usize, size: usize) -> *mut c_void {
    // SAFETY: `mi_calloc` takes any count and size, overflow included.
    allocated(
        unsafe { libmimalloc_sys::mi_calloc(count, size) },
        count.saturating_mul(size),
    )
}

unsafe extern "C" fn ts_realloc(pointer: *mut c_void, size: usize) -> *mut c_void {
    // SAFETY: tree-sitter passes null or a pointer these functions returned.
    allocated(unsafe { libmimalloc_sys::mi_realloc(pointer, size) }, size)
}

/// mimalloc keeps freed pages for reuse; a release (a memory gate's relief,
/// the daemon going idle) hands them back to the system.
fn collect_free_pages() {
    // SAFETY: takes no pointer; frees only pages mimalloc holds free.
    unsafe { libmimalloc_sys::mi_collect(true) }
}
