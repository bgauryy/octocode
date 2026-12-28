mod catalog;
mod defaults;
mod directory;
pub(crate) mod identity;
mod invocation;
mod kept;
mod manifest;
mod probe;
mod route;
mod types;
mod user_config;
mod workspace_root;

pub(crate) use catalog::configuration_section;
pub use catalog::{
    ROUTED_EXTENSIONS, available_server_languages, default_server_for_file, detect_language_id,
    detect_language_id_for_workspace, routed_extensions_for, typescript_server_fallback,
};
pub use catalog::{failure_after_launch, install_hint};
pub use defaults::{
    allow_build_wrappers, rust_analyzer_headless_options, scip_consent,
    serves_requests_concurrently,
};
pub(crate) use defaults::{
    apply_server_default_options, is_as_is_launch, is_gopls_command, project_config_files,
    share_go_cpu, workspace_symbol_cap_advice, workspace_symbol_limit,
};
pub use directory::{
    default_server_for_directory, directory_languages, directory_languages_with_options,
    directory_representative, directory_representative_with_options,
    typescript_server_fallback_for_directory,
};
pub(crate) use identity::launch_identity;
pub(super) use invocation::current_node_command;
pub(crate) use invocation::{is_generic_interpreter_command, is_rust_analyzer_command};
pub use manifest::ProjectManifests;
pub use probe::{
    CommandProbeError, is_command_available, repository_toolchain_refusal, server_command_resolves,
};
pub(crate) use probe::{PROBE_POLL, ProbeError, probe_command_stdout, run_command_quiet};
pub use types::{FETCHED_CODE_REFUSAL, LspDiscoveryOptions};
pub use user_config::{
    UserConfigReport, route_problems, user_config_problems_for, user_config_reports,
    workspace_root_for_file,
};
pub use workspace_root::{
    member_projects_under, representative_skipped_dirs, representative_source_for,
    workspace_member_projects, workspace_root_languages, workspace_root_marker_names,
};

pub(crate) fn is_clangd_command(command: &str) -> bool {
    defaults::server_stem(command).as_deref() == Some("clangd")
}

#[cfg(test)]
mod tests;
