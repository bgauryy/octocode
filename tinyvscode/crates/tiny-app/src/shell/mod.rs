//! The window shell: top bar, top menu, welcome screen, panels, overlays, menus, commands,
//! search, notifications, quit, the tree watcher, web tabs and scripted smoke runs.

pub(crate) mod commands;
pub(crate) mod dialog_os;
pub(crate) mod dnd;
pub(crate) mod list_nav;
pub(crate) mod menu;
pub(crate) mod notify_view;
pub(crate) mod overlay;
pub(crate) mod panels;
pub(crate) mod quit;
pub(crate) mod search_view;
#[cfg(any(test, feature = "scripted"))]
pub(crate) mod smoke;
#[cfg(not(any(test, feature = "scripted")))]
#[path = "smoke_off.rs"]
pub(crate) mod smoke;
pub(crate) mod top_bar;
pub(crate) mod top_menu;
pub(crate) mod watch;
pub(crate) mod web;
pub(crate) mod welcome;
