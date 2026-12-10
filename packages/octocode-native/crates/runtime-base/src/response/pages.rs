//! Shared pagination facts and explicit remaining-evidence disclosures.
mod facts;
mod publish;
mod remainder;
pub use facts::{PageFacts, SpanFacts};
pub use octocode_engine::text::counted;
pub use publish::{drop_echoes, echo_units, without_echoes};
pub(crate) use publish::{publish_rows, state_out_of_range};
pub use remainder::bounded;
