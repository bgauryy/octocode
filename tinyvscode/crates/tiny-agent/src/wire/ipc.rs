//! Cross-platform zero-`unsafe` local IPC transport (`Unix` domain sockets and authenticated
//! `127.0.0.1` loopback token endpoints), owned by [`tiny_config::ipc`].

pub use tiny_config::ipc::{
    CONNECT_TIMEOUT, LocalListener, LocalStream, generate_fallback_token_bytes, socket,
};
