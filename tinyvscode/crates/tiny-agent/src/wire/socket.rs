//! Window socket paths, private fallback directories, and workspace socket discovery,
//! owned by [`tiny_config::ipc::socket`].

pub use tiny_config::ipc::socket::{
    FALLBACK_BASE, FNV1A64_INIT, LocalListener, LocalStream, MAX_SOCKET_PATH, SOCKET_ENV,
    SUN_PATH_LEN, bind_path, bind_path_in, candidates, candidates_in, check_private_dir,
    check_socket_path, create_private_dir, create_run_dir, discover, discover_in, fallback_dir,
    fnv1a64, fnv1a64_step, home_root_hash, owner, root_hash, run_dir, socket_path,
};
