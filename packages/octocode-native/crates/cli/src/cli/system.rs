//! System commands: authentication and cache maintenance.
//!
//! These wrap [`ToolRuntime`] to surface credential state and login/logout —
//! the environment-management side of the CLI, distinct from tool dispatch in
//! the parent module.
use super::write_json;
use octocode_contract_types::ErrorCode;
use octocode_native::runtime::{
    AuthStatus, ErrorClass, LoginPlan, LoginTarget, ToolRuntime, Verification,
};
use octocode_providers::github::GITHUB_LOGIN_COMMAND;
use octocode_runtime_base::response::exit::ExitClass;
use serde_json::json;

/// A failed auth command: the one `{error, errorCode, errorClass}` envelope (JSON) or
/// the message and its next step (text), exiting by the code's class.
fn auth_failure(code: ErrorCode, message: &str, next_step: Option<&str>, json_out: bool) -> u8 {
    super::emit_error(code, message, json_out);
    if let Some(next_step) = next_step.filter(|_| !json_out) {
        eprintln!("{next_step}");
    }
    super::exit_code(ExitClass::of(code))
}

/// The token environment variables, in the order the runtime reads them.
fn token_vars() -> String {
    octocode_runtime_base::config::ENV_TOKEN_VARS.join(" / ")
}

/// The next step of a missing or unusable login.
fn login_next_step() -> String {
    format!("Run `{GITHUB_LOGIN_COMMAND}`, or set {}.", token_vars())
}

pub(super) async fn auth_status(runtime: &ToolRuntime, json_out: bool) -> u8 {
    let status = runtime.auth_status().await;
    let AuthStatus {
        host,
        source,
        verification,
        actor,
        quota,
    } = &status;
    // Not authenticated is the documented auth exit (4), whatever the mode.
    let unauthenticated = super::exit_code(ExitClass::Failed(ErrorClass::Refused));
    if json_out {
        let written = write_json(&json!({
            "authenticated": verification.authenticated(),
            "verification": verification.as_str(),
            "username": actor,
            "hostname": host,
            "tokenSource": source,
            "quota": quota,
        }));
        return match written {
            0 if verification.authenticated() => 0,
            0 => unauthenticated,
            failed => failed,
        };
    }
    match verification {
        Verification::Verified | Verification::Unverified => {
            let note = if *verification == Verification::Unverified {
                "; unverified: GitHub could not be reached"
            } else {
                ""
            };
            let header = match actor {
                Some(label) => format!("authenticated as {label} (source: {source}{note})"),
                None => format!("authenticated (source: {source}{note})"),
            };
            let written = super::output::write_text(&header);
            if written != 0 {
                return written;
            }
            for bucket in quota {
                let row = format!(
                    "quota {}: {}/{} left, resets {}",
                    bucket.resource, bucket.remaining, bucket.limit, bucket.reset_at
                );
                let written = super::output::write_text(&row);
                if written != 0 {
                    return written;
                }
            }
            0
        }
        Verification::Invalid => {
            let _ = super::output::write_err(&format!(
                "invalid token (source: {source}): GitHub rejected it (HTTP 401)"
            ));
            let _ = super::output::write_err(&format!(
                "Run `{GITHUB_LOGIN_COMMAND}`, or fix or unset the token; an invalid env token overrides stored login."
            ));
            unauthenticated
        }
        Verification::None => {
            let _ = super::output::write_err("unauthenticated");
            let _ = super::output::write_err(&login_next_step());
            unauthenticated
        }
    }
}

pub(super) async fn login(
    runtime: &ToolRuntime,
    hostname: Option<&str>,
    force: bool,
    refresh: bool,
    json_out: bool,
) -> u8 {
    // `--hostname` overrides the configured GitHub host for enterprise device
    // login; otherwise the host derived from `github.apiUrl`.
    let target = match runtime.login_target(hostname) {
        Ok(target) => target,
        Err((code, message)) => return auth_failure(code, &message, None, json_out),
    };
    match runtime.login_plan(&target, force, refresh) {
        LoginPlan::Refresh => refresh_login(runtime, &target, json_out).await,
        LoginPlan::AlreadyAuthenticated { actor } => {
            already_authenticated(&actor, &target.host, json_out)
        }
        LoginPlan::DeviceFlow { env_override } => {
            // Non-fatal: the environment token keeps winning until it is unset.
            if let Some(var) = env_override.filter(|_| !json_out) {
                eprintln!(
                    "⚠ {var} is set and takes priority over stored credentials until you unset it."
                );
            }
            use std::io::IsTerminal;
            if !std::io::stdin().is_terminal() {
                let message = format!(
                    "login requires an interactive terminal, or set {}.",
                    token_vars()
                );
                return auth_failure(ErrorCode::InvalidInput, &message, None, json_out);
            }
            device_login(runtime, &target, json_out).await
        }
    }
}

/// `auth login --refresh`: exchange the stored refresh token.
async fn refresh_login(runtime: &ToolRuntime, target: &LoginTarget, json_out: bool) -> u8 {
    let result = runtime.refresh_login(target).await;
    if result.success {
        let host_label = result.hostname.as_deref().unwrap_or("github.com");
        if json_out {
            return write_json(&json!({
                "success": true,
                "action": "refresh",
                "hostname": host_label,
                "username": result.username,
            }));
        }
        eprintln!("Refreshed credentials for {host_label}");
        return 0;
    }
    let error = result
        .error
        .as_deref()
        .unwrap_or("The stored credential could not be refreshed.");
    auth_failure(
        ErrorCode::Authentication,
        error,
        Some(&login_next_step()),
        json_out,
    )
}

/// A live stored OAuth credential for `host`: left in place.
fn already_authenticated(actor: &str, host: &str, json_out: bool) -> u8 {
    if json_out {
        return write_json(&json!({
            "success": true,
            "action": "none",
            "alreadyAuthenticated": true,
            "hostname": host,
            "username": actor,
        }));
    }
    let label = if actor.is_empty() { host } else { actor };
    super::output::write_text(&format!(
        "Already authenticated as {label} on {host}. Use `--force` to switch accounts."
    ))
}

/// The device flow; the old login stays until the replacement has been
/// authenticated and saved.
async fn device_login(runtime: &ToolRuntime, target: &LoginTarget, json_out: bool) -> u8 {
    match runtime.device_login(target).await {
        Ok(signed_in) => {
            if json_out {
                return write_json(&json!({
                    "success": true,
                    "action": "login",
                    "hostname": signed_in.host,
                    "username": signed_in.actor,
                }));
            }
            super::output::write_err(&format!(
                "Authenticated as {} on {}",
                signed_in.actor, signed_in.host
            ))
        }
        Err(error) => auth_failure(
            error.kind.code(),
            &error.message,
            Some(&login_next_step()),
            json_out,
        ),
    }
}

pub(super) fn logout(runtime: &ToolRuntime, json_out: bool) -> u8 {
    logout_with(
        runtime,
        &|host| runtime.delete_github_credential(host),
        json_out,
    )
}

fn logout_with(
    runtime: &ToolRuntime,
    delete: &dyn Fn(&str) -> Result<(), octocode_github::ProviderError>,
    json_out: bool,
) -> u8 {
    let view = runtime.inspect_config();
    // Status, login and logout target the one credential host.
    let host = runtime.github_credential_host();
    match delete(&host) {
        Ok(()) if json_out => {
            write_json(&json!({"loggedOut": true, "hostname": host, "home": view.home}))
        }
        Ok(()) => {
            eprintln!(
                "Removed Octocode credentials for {host} from {} and the OS store. Environment and gh credentials are unchanged.",
                view.home.display()
            );
            0
        }
        Err(error) => auth_failure(error.kind.code(), &error.message, None, json_out),
    }
}

#[cfg(test)]
mod auth_tests;
