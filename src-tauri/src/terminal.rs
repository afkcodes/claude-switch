//! Opens terminal windows: one running `claude auth login` to add an account,
//! or one where every `claude` uses a single account (CLAUDE_CONFIG_DIR).

use crate::paths;
use crate::store::Profile;
use crate::util::{self, sh_quote, Res};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn find_claude() -> Option<PathBuf> {
    let home = paths::home();
    [
        home.join(".local/bin/claude"),
        home.join(".claude/local/claude"),
        home.join(".npm-global/bin/claude"),
        home.join(".bun/bin/claude"),
        home.join(".volta/bin/claude"),
        PathBuf::from("/opt/homebrew/bin/claude"),
        PathBuf::from("/usr/local/bin/claude"),
        PathBuf::from("/usr/bin/claude"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .or_else(|| util::find_in_path("claude"))
}

/// Shell snippet that runs `claude <args>`, falling back to the user's shell
/// to find it on PATH. `args` must already be shell-quoted.
fn run_claude(args: &str) -> String {
    let claude = find_claude()
        .map(|p| sh_quote(&p.to_string_lossy()))
        .unwrap_or_else(|| "''".into());
    format!(
        r#"CLAUDE={claude}
if [ -n "$CLAUDE" ] && [ -x "$CLAUDE" ]; then
  "$CLAUDE" {args}
else
  "${{SHELL:-/bin/sh}}" -ilc 'claude "$@"' claude {args}
fi"#
    )
}

/// Script for adding an account to the menu bar login.
fn login_script(email: Option<&str>) -> String {
    let args = match email {
        Some(e) => format!("auth login --email {}", sh_quote(e)),
        None => "auth login".into(),
    };
    format!(
        r#"#!/bin/sh
# Written by Claude Switch to sign in to another Claude account.
clear 2>/dev/null
printf '\n  \033[1mClaude Switch\033[0m  sign in to a Claude account\n\n'
{run}
status=$?
echo
if [ "$status" -eq 0 ]; then
  printf '  \033[32mSigned in.\033[0m Claude Switch saves this account automatically.\n'
else
  printf '  Sign-in did not finish (exit %s). Retry from Claude Switch.\n' "$status"
fi
printf '\n  Press Enter to close this window. '
read _ 2>/dev/null
"#,
        run = run_claude(&args)
    )
}

/// Script for a window pinned to one account.
fn account_script(p: &Profile, dir: &Path, needs_login: bool, cwd: Option<&Path>) -> String {
    let login = if needs_login {
        format!(
            "printf '  First time using this account here: sign in once in the browser.\\n\\n'\n{}\necho\n",
            run_claude(&format!("auth login --email {}", sh_quote(&p.email)))
        )
    } else {
        String::new()
    };
    let cwd = cwd
        .map(|c| sh_quote(&c.to_string_lossy()))
        .unwrap_or_else(|| "\"$HOME\"".into());
    format!(
        r#"#!/bin/sh
# Written by Claude Switch: a terminal where Claude Code uses one account.
CLAUDE_CONFIG_DIR={dir}
export CLAUDE_CONFIG_DIR
printf '\033]0;%s\007' {title}
clear 2>/dev/null
printf '\n  \033[1m%s\033[0m  %s\n  Every claude command in this window uses this account.\n\n' {label} {email}
{login}cd {cwd} 2>/dev/null || cd "$HOME"
exec "${{SHELL:-/bin/sh}}" -il
"#,
        dir = sh_quote(&dir.to_string_lossy()),
        title = sh_quote(&format!("Claude Code · {}", p.label)),
        label = sh_quote(&p.label),
        email = sh_quote(&p.email),
    )
}

pub fn open_login(email: Option<&str>) -> Res<()> {
    launch("sign-in", &login_script(email))
}

pub fn open_account(p: &Profile, dir: &Path, needs_login: bool, cwd: Option<&Path>) -> Res<()> {
    launch(&format!("account-{}", p.id), &account_script(p, dir, needs_login, cwd))
}

/// Writes the script next to the app's data and opens it in a terminal.
fn launch(name: &str, script: &str) -> Res<()> {
    let dir = paths::app_dir().join("scripts");
    util::ensure_private_dir(&paths::app_dir())?;
    util::ensure_private_dir(&dir)?;
    let fail = "Could not open a terminal window.";

    #[cfg(target_os = "macos")]
    {
        let path = dir.join(format!("{name}.command"));
        util::atomic_write(&path, script.as_bytes(), 0o700)?;
        let ok = Command::new("/usr/bin/open")
            .arg(&path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            Ok(())
        } else {
            Err(fail.into())
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        use std::process::Stdio;
        let path = dir.join(format!("{name}.sh"));
        util::atomic_write(&path, script.as_bytes(), 0o700)?;
        let p = path.to_string_lossy().to_string();

        let mut candidates: Vec<(String, Vec<String>)> = Vec::new();
        if let Ok(t) = std::env::var("TERMINAL") {
            if !t.trim().is_empty() {
                candidates.push((t, vec!["-e".into(), p.clone()]));
            }
        }
        let known: &[(&str, &[&str])] = &[
            ("x-terminal-emulator", &["-e"]),
            ("gnome-terminal", &["--"]),
            ("ptyxis", &["--"]),
            ("kgx", &["-e"]),
            ("konsole", &["-e"]),
            ("xfce4-terminal", &["-x"]),
            ("mate-terminal", &["-x"]),
            ("tilix", &["-e"]),
            ("kitty", &[]),
            ("alacritty", &["-e"]),
            ("wezterm", &["start", "--"]),
            ("ghostty", &["-e"]),
            ("foot", &[]),
            ("xterm", &["-e"]),
        ];
        for (bin, pre) in known {
            let mut args: Vec<String> = pre.iter().map(|s| s.to_string()).collect();
            args.push(p.clone());
            candidates.push((bin.to_string(), args));
        }

        for (bin, args) in candidates {
            let exe = if bin.contains('/') {
                Some(PathBuf::from(&bin)).filter(|p| p.is_file())
            } else {
                util::find_in_path(&bin)
            };
            let Some(exe) = exe else { continue };
            if let Ok(mut child) = Command::new(exe)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
        }
        Err(fail.into())
    }
}
