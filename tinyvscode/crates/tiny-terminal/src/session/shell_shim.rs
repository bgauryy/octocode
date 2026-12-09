//! Zero-config `OSC 133` + `OSC 7` shell-integration shims for interactive `zsh`, `bash`, and
//! `fish` sessions (disabled when `TINYEDITOR_SHELL_INTEGRATION=0`).
//!
//! Each shim sources the user's normal rc files first and registers prompt/command hooks *after*
//! so prompt frameworks (`oh-my-zsh`, `starship`, `p10k`) do not clobber `OSC 133;A/C/D`.

use std::path::Path;

const ZSH_ENV_SHIM: &str = r#"if [ -n "${TINYEDITOR_USER_ZDOTDIR:-}" ]; then
  ZDOTDIR="$TINYEDITOR_USER_ZDOTDIR"
else
  unset ZDOTDIR
fi
[ -f "${ZDOTDIR:-$HOME}/.zshenv" ] && builtin source "${ZDOTDIR:-$HOME}/.zshenv"
if [ -n "${TINYEDITOR_SHIM_ZDOTDIR:-}" ]; then
  ZDOTDIR="$TINYEDITOR_SHIM_ZDOTDIR"
fi
"#;

const ZSH_PROFILE_SHIM: &str = r#"if [ -n "${TINYEDITOR_USER_ZDOTDIR:-}" ]; then
  ZDOTDIR="$TINYEDITOR_USER_ZDOTDIR"
else
  unset ZDOTDIR
fi
[ -f "${ZDOTDIR:-$HOME}/.zprofile" ] && builtin source "${ZDOTDIR:-$HOME}/.zprofile"
if [ -n "${TINYEDITOR_SHIM_ZDOTDIR:-}" ]; then
  ZDOTDIR="$TINYEDITOR_SHIM_ZDOTDIR"
fi
"#;

const ZSH_RC_SHIM: &str = r#"if [ -n "${TINYEDITOR_USER_ZDOTDIR:-}" ]; then
  export ZDOTDIR="$TINYEDITOR_USER_ZDOTDIR"
  unset TINYEDITOR_USER_ZDOTDIR
else
  unset ZDOTDIR
fi
unset TINYEDITOR_SHIM_ZDOTDIR
[ -f "${ZDOTDIR:-$HOME}/.zshrc" ] && builtin source "${ZDOTDIR:-$HOME}/.zshrc"

if [ "${TINYEDITOR_SHELL_INTEGRATION:-1}" != "0" ]; then
  __tinyeditor_in_cmd=0
  __tinyeditor_preexec() {
    __tinyeditor_in_cmd=1
    builtin printf '\e]133;C\e\\'
  }
  __tinyeditor_precmd() {
    local __te_status=$?
    if [ "$__tinyeditor_in_cmd" = "1" ]; then
      builtin printf '\e]133;D;%d\e\\' "$__te_status"
      __tinyeditor_in_cmd=0
    fi
    builtin printf '\e]7;file://%s%s\e\\\e]133;A\e\\' "${HOST:-localhost}" "$PWD"
  }
  autoload -Uz add-zsh-hook 2>/dev/null && {
    add-zsh-hook precmd __tinyeditor_precmd
    add-zsh-hook preexec __tinyeditor_preexec
  }
fi
"#;

const ZSH_LOGIN_SHIM: &str = r#"if [ -n "${TINYEDITOR_USER_ZDOTDIR:-}" ]; then
  ZDOTDIR="$TINYEDITOR_USER_ZDOTDIR"
else
  unset ZDOTDIR
fi
[ -f "${ZDOTDIR:-$HOME}/.zlogin" ] && builtin source "${ZDOTDIR:-$HOME}/.zlogin"
"#;

const BASH_RC_SHIM: &str = r#"[ -f /etc/profile ] && . /etc/profile
if [ -f "$HOME/.bash_profile" ]; then
  . "$HOME/.bash_profile"
elif [ -f "$HOME/.bash_login" ]; then
  . "$HOME/.bash_login"
elif [ -f "$HOME/.profile" ]; then
  . "$HOME/.profile"
fi
[ -f "$HOME/.bashrc" ] && . "$HOME/.bashrc"

if [ "${TINYEDITOR_SHELL_INTEGRATION:-1}" != "0" ]; then
  __tinyeditor_started=0
  PS0="${PS0:-}\[\e]133;C\e\\\]"
  __tinyeditor_prompt() {
    local __te_status=$?
    if [ "$__tinyeditor_started" = "1" ]; then
      builtin printf '\e]133;D;%d\e\\' "$__te_status"
    fi
    __tinyeditor_started=1
    builtin printf '\e]7;file://%s%s\e\\\e]133;A\e\\' "${HOSTNAME:-localhost}" "$PWD"
  }
  PROMPT_COMMAND="__tinyeditor_prompt${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
fi
"#;

const FISH_CONF_SHIM: &str = r#"if test "$TINYEDITOR_SHELL_INTEGRATION" != "0"
    function __tinyeditor_preexec --on-event fish_preexec
        printf '\e]133;C\e\\'
    end
    function __tinyeditor_postexec --on-event fish_postexec
        printf '\e]133;D;%d\e\\' $status
    end
    function __tinyeditor_prompt --on-event fish_prompt
        printf '\e]7;file://%s%s\e\\\e]133;A\e\\' (hostname) "$PWD"
    end
end
"#;

pub(super) fn shell_integration_enabled() -> bool {
    !matches!(
        std::env::var("TINYEDITOR_SHELL_INTEGRATION")
            .ok()
            .as_deref()
            .map(str::trim),
        Some("0" | "false" | "off")
    )
}

/// Extracts the normalized shell/command basename across `/` and `\` separators, stripping `.exe`.
pub fn shell_basename(program: &str) -> &str {
    let file = program
        .trim()
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("");
    if file.len() > 4 && file[file.len() - 4..].eq_ignore_ascii_case(".exe") {
        &file[..file.len() - 4]
    } else {
        file
    }
}

fn is_integrated_shell(name: &str) -> bool {
    matches!(name, "zsh" | "bash" | "fish")
}

/// Applies non-invasive `OSC 133` + `OSC 7` integration shims to `(program, args, env_vec)` when
/// launching an interactive shell.
pub(super) fn apply_shell_integration(
    home: &Path,
    program: &str,
    args: &mut Vec<String>,
    env_vec: &mut Vec<(String, String)>,
) {
    if !shell_integration_enabled() {
        return;
    }
    let shell_name = shell_basename(program);
    let root = home.join("shell-integration");

    match shell_name {
        "zsh" => {
            let zdir = root.join("zsh");
            if write_if_changed(&zdir.join(".zshenv"), ZSH_ENV_SHIM).is_ok()
                && write_if_changed(&zdir.join(".zprofile"), ZSH_PROFILE_SHIM).is_ok()
                && write_if_changed(&zdir.join(".zshrc"), ZSH_RC_SHIM).is_ok()
                && write_if_changed(&zdir.join(".zlogin"), ZSH_LOGIN_SHIM).is_ok()
            {
                if let Some(prev) = std::env::var_os("ZDOTDIR").filter(|v| !v.is_empty()) {
                    env_vec.push((
                        "TINYEDITOR_USER_ZDOTDIR".to_owned(),
                        prev.to_string_lossy().into_owned(),
                    ));
                }
                let zdir_str = zdir.to_string_lossy().into_owned();
                env_vec.push(("TINYEDITOR_SHIM_ZDOTDIR".to_owned(), zdir_str.clone()));
                env_vec.push(("ZDOTDIR".to_owned(), zdir_str));
            }
        }
        "bash" => {
            let rc = root.join("bash").join("bashrc");
            if write_if_changed(&rc, BASH_RC_SHIM).is_ok() {
                *args = vec!["--rcfile".to_owned(), rc.to_string_lossy().into_owned()];
            }
        }
        "fish" => {
            let conf = root
                .join("fish")
                .join("fish")
                .join("vendor_conf.d")
                .join("tinyeditor.fish");
            if write_if_changed(&conf, FISH_CONF_SHIM).is_ok() {
                let fish_xdg = root.join("fish").to_string_lossy().into_owned();
                let merged = match std::env::var("XDG_DATA_DIRS") {
                    Ok(existing) if !existing.is_empty() => format!("{fish_xdg}:{existing}"),
                    _ => format!("{fish_xdg}:/usr/local/share:/usr/share"),
                };
                env_vec.push(("XDG_DATA_DIRS".to_owned(), merged));
            }
        }
        _ => {}
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "returns None on non-Unix platforms when no explicit shell is supplied"
)]
pub(super) fn resolve_shell(
    home: &Path,
    program: Option<(String, Vec<String>)>,
    env_vec: &mut Vec<(String, String)>,
) -> Option<(String, Vec<String>)> {
    if let Some((prog, mut args)) = program {
        let base = shell_basename(&prog);
        if args.is_empty() && is_integrated_shell(base) {
            if base != "bash" {
                args.push("-l".to_owned());
            }
            apply_shell_integration(home, &prog, &mut args, env_vec);
        }
        return Some((prog, args));
    }
    #[cfg(unix)]
    {
        let (prog, mut args) = super::local_pty::default_shell_command();
        apply_shell_integration(home, &prog, &mut args, env_vec);
        Some((prog, args))
    }
    #[cfg(not(unix))]
    {
        let _ = (home, env_vec);
        None
    }
}

fn write_if_changed(path: &Path, content: &str) -> std::io::Result<()> {
    if let Ok(existing) = std::fs::read_to_string(path)
        && existing == content
    {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_basename_normalizes_unix_and_windows_executables() {
        assert_eq!(shell_basename("/bin/zsh"), "zsh");
        assert_eq!(shell_basename("/opt/homebrew/bin/fish"), "fish");
        assert_eq!(
            shell_basename(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
            "powershell"
        );
        assert_eq!(shell_basename(r"C:\Program Files\Git\bin\bash.EXE"), "bash");
    }

    #[test]
    fn configured_interactive_shells_receive_integration_while_commands_stay_untouched() {
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-shim-tests");
        std::fs::create_dir_all(&base).unwrap();
        let home = tempfile::tempdir_in(base).unwrap();

        let mut zsh_env = Vec::new();
        let (zprog, zargs) = resolve_shell(
            home.path(),
            Some(("/bin/zsh".into(), Vec::new())),
            &mut zsh_env,
        )
        .unwrap();
        assert_eq!(zprog, "/bin/zsh");
        assert_eq!(zargs, vec!["-l"]);
        assert!(zsh_env.iter().any(|(k, _)| k == "ZDOTDIR"));

        let mut bash_env = Vec::new();
        let (_, bargs) = resolve_shell(
            home.path(),
            Some(("/bin/bash".into(), Vec::new())),
            &mut bash_env,
        )
        .unwrap();
        assert_eq!(bargs.first().map(String::as_str), Some("--rcfile"));

        let mut cmd_env = Vec::new();
        let (_, cargs) = resolve_shell(
            home.path(),
            Some(("/bin/zsh".into(), vec!["-c".into(), "echo hi".into()])),
            &mut cmd_env,
        )
        .unwrap();
        assert_eq!(cargs, vec!["-c", "echo hi"]);
        assert!(cmd_env.is_empty());

        let mut cli_env = Vec::new();
        let (aprog, aargs) = resolve_shell(
            home.path(),
            Some(("claude".into(), Vec::new())),
            &mut cli_env,
        )
        .unwrap();
        assert_eq!(aprog, "claude");
        assert!(aargs.is_empty());
        assert!(cli_env.is_empty());
    }
}
