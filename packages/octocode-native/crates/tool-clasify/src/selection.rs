//! What judging a row's units shares: how units are packed into provider
//! requests and answered ([`judge`]). How a tool's rows become units lives one
//! layer lower, in [`crate::row_units`], shared with `source_capture`.

pub mod judge;
#[cfg(test)]
pub(crate) mod long_window_fake;
#[cfg(test)]
pub(crate) mod transient_fake;
pub use judge::section_question;
