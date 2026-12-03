//! Deterministic native Octocode configuration.
mod acquire;
mod dotenv;
mod edit;
mod json_edit;
#[cfg(test)]
mod layering_tests;
mod loader;
mod manage;
mod report;
mod resolver;
mod types;
mod validation;
pub use acquire::acquire_config_input;
pub(crate) use acquire::octocode_home;
pub use dotenv::parse_env;
pub use edit::{
    backup_path, config_revision, edit_scoped_env, read_private_config, replace_private_config,
    validate_env_edit,
};
pub use json_edit::{JsonEditError, edit_config_json, parse_config_json};
pub(crate) use loader::load_config;
pub use manage::{SettingEdit, edit_setting, inspect_management};
pub use report::{SettingReport, known_env_report, setting_report, setting_reports};
pub(crate) use resolver::get_config_value;
#[cfg(test)]
pub(crate) use resolver::resolve_sections;
pub use resolver::{
    inspector_data, is_cache_enabled, is_persistent_storage_enabled, resolve_config,
    saves_cached_local_results, saves_local_results,
};
pub use types::*;

/// Shell directory labels. Runtime scope uses its explicit working directory.
pub const SHELL_DIRECTORY_ENV: &[&str] = &["PWD", "OLDPWD"];

#[cfg(test)]
mod tests;
