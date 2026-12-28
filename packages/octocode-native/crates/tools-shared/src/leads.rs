//! Follow-up leads shared by several tools, built once: leads one tool
//! offers into another (so no tool imports the target tool's internals) and the
//! prose hint beside them; an empty search's broadening is
//! `octocode_runtime_base::response::broaden`.

pub mod files_listing;
pub mod find_file;
pub mod gh_file_read;
pub mod skipped;
pub mod unparsed;
pub mod window_reads;
