//! Optional shell integration (zsh, bash): in a folder marked with
//! `.claude-account` (or any folder below it), export CLAUDE_CONFIG_DIR so
//! `claude` uses that account. The marker names the account by name, email or
//! id, looked up in `~/.claude-switch/accounts`, which the app keeps current.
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
# CLAUDE_CONFIG_DIR so `claude` uses that account. The file holds an account
# name, email or id (first non-comment line). The nearest file wins. Leaves
# alone any CLAUDE_CONFIG_DIR you set yourself.
_claude_switch_hook() {
  _cs_dir=$PWD
  _cs_val=
  while :; do
    if [ -r "$_cs_dir/.claude-account" ]; then
      while IFS= read -r _cs_line || [ -n "$_cs_line" ]; do
        _cs_line=${_cs_line#"${_cs_line%%[![:space:]]*}"}
        _cs_line=${_cs_line%"${_cs_line##*[![:space:]]}"}
        case $_cs_line in '' | '#'*) continue ;; esac
        _cs_val=$_cs_line
        break
      done < "$_cs_dir/.claude-account"
      break
    fi
    { [ -z "$_cs_dir" ] || [ "$_cs_dir" = / ]; } && break
    _cs_dir=${_cs_dir%/*}
    [ -z "$_cs_dir" ] && _cs_dir=/
  done

  # Resolve the name to an account (cached until the marker or value changes).
  _cs_key="$_cs_dir|$_cs_val"
  if [ -z "$_cs_val" ]; then
    _CLAUDE_SWITCH_KEY= _CLAUDE_SWITCH_HIT= _CLAUDE_SWITCH_NAME=
  elif [ "$_cs_key" != "${_CLAUDE_SWITCH_KEY-}" ]; then
    _CLAUDE_SWITCH_KEY=$_cs_key
    _CLAUDE_SWITCH_HIT=
    _CLAUDE_SWITCH_NAME=
    _cs_want=$(printf '%s' "$_cs_val" | tr '[:upper:]' '[:lower:]')
    if [ -r "$HOME/.claude-switch/accounts" ]; then
      while IFS=$'\t' read -r _cs_id _cs_label _cs_email _cs_name; do
        if [ "$_cs_want" = "$_cs_id" ] || [ "$_cs_want" = "$_cs_label" ] || [ "$_cs_want" = "$_cs_email" ]; then
          _CLAUDE_SWITCH_HIT=$HOME/.claude-switch/sessions/$_cs_id
          _CLAUDE_SWITCH_NAME=$_cs_name
          break
        fi
      done < "$HOME/.claude-switch/accounts"
    fi
    if [ -z "$_CLAUDE_SWITCH_HIT" ] || [ ! -d "$_CLAUDE_SWITCH_HIT" ]; then
      _CLAUDE_SWITCH_HIT=
      printf 'claude-switch: no account named "%s" (from %s/.claude-account)\n' "$_cs_val" "${_cs_dir%/}" >&2
    fi
  fi
  _cs_target=$_CLAUDE_SWITCH_HIT

  if [ -n "$_cs_target" ]; then
    if [ -z "${CLAUDE_CONFIG_DIR-}" ] || [ "${CLAUDE_CONFIG_DIR-}" = "${_CLAUDE_SWITCH_DIR-}" ]; then
      if [ "${CLAUDE_CONFIG_DIR-}" != "$_cs_target" ]; then
        printf 'claude-switch: Claude Code uses %s here' "$_CLAUDE_SWITCH_NAME" >&2
        [ -e "$_cs_target/.needs-login" ] && printf ' (sign in with this account when claude asks)' >&2
        printf '\n' >&2
      fi
      export CLAUDE_CONFIG_DIR="$_cs_target"
      _CLAUDE_SWITCH_DIR=$_cs_target
    fi
  elif [ -n "${_CLAUDE_SWITCH_DIR-}" ] && [ "${CLAUDE_CONFIG_DIR-}" = "$_CLAUDE_SWITCH_DIR" ]; then
    unset CLAUDE_CONFIG_DIR _CLAUDE_SWITCH_DIR
  fi

  # Tell the menu bar app which account this tab uses (it cannot read a
  # login shell's environment). Written only when it changes.
  if [ -n "${_CLAUDE_SWITCH_TTY-}" ] && [ "${_CLAUDE_SWITCH_SEEN-x}" != "${CLAUDE_CONFIG_DIR-}" ] \
    && [ -d "$HOME/.claude-switch/tty" ]; then
    printf '%s\t%s\n' "$$" "${CLAUDE_CONFIG_DIR-}" > "$HOME/.claude-switch/tty/$_CLAUDE_SWITCH_TTY" 2>/dev/null
    _CLAUDE_SWITCH_SEEN=${CLAUDE_CONFIG_DIR-}
  fi
  unset _cs_dir _cs_val _cs_line _cs_key _cs_want _cs_id _cs_label _cs_email _cs_name _cs_target
}
_CLAUDE_SWITCH_TTY=${TTY-}
[ -n "$_CLAUDE_SWITCH_TTY" ] || _CLAUDE_SWITCH_TTY=$(tty 2>/dev/null) || _CLAUDE_SWITCH_TTY=
_CLAUDE_SWITCH_TTY=${_CLAUDE_SWITCH_TTY##*/}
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
