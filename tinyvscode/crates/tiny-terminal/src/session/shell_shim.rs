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

/// Applies non-invasive `OSC 133` + `OSC 7` integration shims to `(program, args, env_vec)` when
/// launching the user's default interactive shell (`explicit_program == false`).
pub(super) fn apply_shell_integration(
    home: &Path,
    program: &str,
    args: &mut Vec<String>,
    env_vec: &mut Vec<(String, String)>,
) {
    if !shell_integration_enabled() {
        return;
    }
    let shell_name = Path::new(program)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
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
    reason = "returns None on non-Unix platforms"
)]
pub(super) fn resolve_shell(
    home: &Path,
    program: Option<(String, Vec<String>)>,
    env_vec: &mut Vec<(String, String)>,
) -> Option<(String, Vec<String>)> {
    if let Some(explicit) = program {
        return Some(explicit);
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
