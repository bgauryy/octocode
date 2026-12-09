//! UI-free terminal engine: `alacritty_terminal` session, persistent `--pty-daemon`, and inline
//! graphics / shell-integration escape pre-scanner.

#![forbid(unsafe_code)]

pub mod daemon;
pub mod image;
pub mod session;

pub use alacritty_terminal::selection::SelectionType;
pub use alacritty_terminal::term::TermMode;
pub use session::{AnsiPalette, Rgb, Terminal};
