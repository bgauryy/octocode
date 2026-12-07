//! The suggestion list: ranking, accepting an item, and drawing.

mod accept;
mod filter;
mod view;

pub(crate) use accept::{Accept, accept};
pub(crate) use filter::List;
