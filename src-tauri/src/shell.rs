//! Optional shell integration (zsh, bash): in a folder marked with
//! `.claude-account`, export CLAUDE_CONFIG_DIR so `claude` uses that account.
//!
//! The hook is plain shell (no process per prompt beyond a few `test`s) and
//! never overrides a CLAUDE_CONFIG_DIR the user set, including the one an
//! "Open Terminal with This Account" window sets.

use crate::paths;
use crate::util::{self, Res};
use std::fs;
use std::path::PathBuf;

const BEGIN: &str = "# >>> claude-switch >>>";
const END: &str = "# <<< claude-switch <<<";

pub fn hook_file() -> PathBuf {
    paths::switch_home().join("hook.sh")
}

pub const HOOK: &str = r#"# Claude Switch shell integration for zsh and bash.
# Written by the Claude Switch app; local edits are overwritten.
#
# In a folder that has (or sits below) a .claude-account file, exports
# CLAUDE_CONFIG_DIR so `claude` uses that account. Leaves alone any
# CLAUDE_CONFIG_DIR you set yourself.
_claude_switch_hook() {
  _cs_dir=$PWD
  _cs_id=
  while :; do
    if [ -r "$_cs_dir/.claude-account" ]; then
      while IFS= read -r _cs_line || [ -n "$_cs_line" ]; do
        case $_cs_line in '' | '#'*) continue ;; esac
        _cs_id=$_cs_line
        break
      done < "$_cs_dir/.claude-account"
      break
    fi
    { [ -z "$_cs_dir" ] || [ "$_cs_dir" = / ]; } && break
    _cs_dir=${_cs_dir%/*}
    [ -z "$_cs_dir" ] && _cs_dir=/
  done
  case $_cs_id in *[!0-9a-f]*) _cs_id= ;; esac
  [ ${#_cs_id} -eq 12 ] || _cs_id=
  _cs_target=
  if [ -n "$_cs_id" ] && [ -d "$HOME/.claude-switch/sessions/$_cs_id" ]; then
    _cs_target=$HOME/.claude-switch/sessions/$_cs_id
  fi
  if [ -n "$_cs_target" ]; then
    if [ -z "${CLAUDE_CONFIG_DIR-}" ] || [ "${CLAUDE_CONFIG_DIR-}" = "${_CLAUDE_SWITCH_DIR-}" ]; then
      export CLAUDE_CONFIG_DIR="$_cs_target"
      _CLAUDE_SWITCH_DIR=$_cs_target
    fi
  elif [ -n "${_CLAUDE_SWITCH_DIR-}" ] && [ "${CLAUDE_CONFIG_DIR-}" = "$_CLAUDE_SWITCH_DIR" ]; then
    unset CLAUDE_CONFIG_DIR _CLAUDE_SWITCH_DIR
  fi
  unset _cs_dir _cs_id _cs_line _cs_target
}
if [ -n "${ZSH_VERSION-}" ]; then
  autoload -Uz add-zsh-hook
  add-zsh-hook precmd _claude_switch_hook
elif [ -n "${BASH_VERSION-}" ]; then
  case ";${PROMPT_COMMAND-};" in
    *";_claude_switch_hook;"*) ;;
    *) PROMPT_COMMAND="_claude_switch_hook${PROMPT_COMMAND:+;$PROMPT_COMMAND}" ;;
  esac
fi
_claude_switch_hook
"#;

fn block() -> String {
    format!(
        "{BEGIN}\n# Lets folders pick their Claude Code account. Remove from Claude Switch settings.\n\
         [ -f \"$HOME/.claude-switch/hook.sh\" ] && . \"$HOME/.claude-switch/hook.sh\"\n{END}\n"
    )
}

/// Startup files for the shells we support: the user's own shell always, plus
/// the other one if its file already exists.
fn rc_files() -> Vec<PathBuf> {
    let home = paths::home();
    let shell = std::env::var("SHELL").unwrap_or_default();
    let mut files = Vec::new();
    for (name, file) in [("zsh", ".zshrc"), ("bash", ".bashrc")] {
        let path = home.join(file);
        if shell.ends_with(name) || path.exists() {
            files.push(path);
        }
    }
    if files.is_empty() {
        files.push(home.join(".zshrc"));
    }
    files
}

pub fn is_installed() -> bool {
    rc_files()
        .iter()
        .any(|f| fs::read_to_string(f).map(|t| t.contains(BEGIN)).unwrap_or(false))
}

/// Rewrites the hook script so app updates reach existing installs.
pub fn refresh() {
    if is_installed() {
        let _ = write_hook();
    }
}

fn write_hook() -> Res<()> {
    util::ensure_private_dir(&paths::switch_home())?;
    util::atomic_write(&hook_file(), HOOK.as_bytes(), 0o644)
}

pub fn install() -> Res<()> {
    write_hook()?;
    for rc in rc_files() {
        let target = util::resolve_link(&rc);
        let current = fs::read_to_string(&target).unwrap_or_default();
        if current.contains(BEGIN) {
            continue;
        }
        let mut text = current;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&block());
        let mode = util::file_mode(&target).unwrap_or(0o644);
        util::atomic_write(&target, text.as_bytes(), mode)?;
    }
    Ok(())
}

pub fn uninstall() -> Res<()> {
    for rc in rc_files() {
        let target = util::resolve_link(&rc);
        let Ok(text) = fs::read_to_string(&target) else { continue };
        let (Some(start), Some(end)) = (text.find(BEGIN), text.find(END)) else { continue };
        if end < start {
            continue;
        }
        let mut stop = end + END.len();
        if text[stop..].starts_with('\n') {
            stop += 1;
        }
        let mut begin = start;
        // Also drop the blank line install added before the block.
        if text[..begin].ends_with("\n\n") {
            begin -= 1;
        }
        let new = format!("{}{}", &text[..begin], &text[stop..]);
        let mode = util::file_mode(&target).unwrap_or(0o644);
        util::atomic_write(&target, new.as_bytes(), mode)?;
    }
    let _ = fs::remove_file(hook_file());
    Ok(())
}

/// "~/.zshrc and ~/.bashrc" for dialogs.
pub fn rc_display() -> String {
    rc_files()
        .iter()
        .map(|p| crate::sessions::display_path(&p.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" and ")
}
