//! Layer 0 — Wire framing and zero-`unsafe` local IPC primitives (`JSON-RPC 2.0`, Unix domain
//! sockets, authenticated loopback token endpoints, and workspace socket discovery).

pub mod ipc;
pub mod rpc;
pub mod socket;
