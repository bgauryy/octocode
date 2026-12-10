//! Stage 2 — Provider wires (`OpenAI` Chat and Responses, Anthropic, Gemini), SSE stream decoders
//! with KMP secret redaction, `/models` discovery, and curl HTTP transport with automatic
//! cache-extension fallback.

pub(in crate::agent) mod body;
pub(in crate::agent) mod discover;
pub(in crate::agent) mod responses;
pub(in crate::agent) mod stream;
pub(in crate::agent) mod tool_wire;
pub(in crate::agent) mod transport;

pub(in crate::agent) use crate::agent::{
    MAX_CONTEXT_BYTES, Message, Request, State, TurnRole, Wire, instructions,
};
