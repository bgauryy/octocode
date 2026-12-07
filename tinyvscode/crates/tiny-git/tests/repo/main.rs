//! Round trips against real temporary repositories.
//!
//! Each module is `cfg(test)`, as this whole target is, so its helpers count as test code for
//! the workspace lints (`allow-unwrap-in-tests`).

#[cfg(test)]
mod common;
#[cfg(test)]
mod history;
#[cfg(test)]
#[cfg(unix)]
mod restricted;
#[cfg(test)]
mod staging;
