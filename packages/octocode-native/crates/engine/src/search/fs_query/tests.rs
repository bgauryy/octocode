use super::*;
use octocode_test_support::TmpDir;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use crate::error::ErrorKind;
use crate::types::IgnorePolicy;
use crate::types::fs_resume::WalkCursor;
use crate::types::{EntryType, FileKind};

mod cursor;
mod filters;
mod metadata_bounds;
mod no_stat;
mod options;
mod permissions;
mod resume;
mod shared_rules;
mod walk_order;

fn query_file_system_inner(
    options: FileSystemQueryOptions,
) -> Result<FileSystemQueryResult, String> {
    query_file_system(options, &|_, _, _| true, &|| false).map_err(|err| err.reason)
}
