//! Stage 1 — Context engineering: message trust levels & envelopes, system/workspace instructions,
//! prompt-cache retention (`short` · `hybrid` · `long`), compaction checkpoints, and warm-follow subagents.

pub mod cache_policy;
mod cache_usage;
pub(in crate::agent) mod compact;
pub mod envelope;
pub(in crate::agent) mod instructions;
pub mod multimodal;
pub(in crate::agent) mod thinking;
pub(in crate::agent) mod thinking_cut;
pub(in crate::agent) mod warm_follow;

pub(in crate::agent) use crate::agent::{
    CachePolicy, MAX_CONTEXT_BYTES, Message, Request, State, TurnRole, Value, Wire, transport,
    workspace_tools,
};
