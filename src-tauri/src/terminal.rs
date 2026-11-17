//! Opens a terminal running `claude auth login`, which owns the actual
//! browser sign-in. Claude Switch only notices the result and saves it.

use crate::paths;
use crate::util::{self, Res};
use std::path::PathBuf;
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

fn script(email: Option<&str>) -> String {
    let claude = find_claude()
        .map(|p| util::sh_quote(&p.to_string_lossy()))
        .unwrap_or_else(|| "''".into());
    let args = email
        .map(|e| format!(" --email {}", util::sh_quote(e)))
        .unwrap_or_default();
    format!(
        r#"#!/bin/sh
# Written by Claude Switch to sign in to another Claude account.
clear 2>/dev/null
printf '\n  \033[1mClaude Switch\033[0m  sign in to a Claude account\n\n'
CLAUDE={claude}
if [ -n "$CLAUDE" ] && [ -x "$CLAUDE" ]; then
  "$CLAUDE" auth login{args}
else
  # Not in a known location: let the user's shell find it on PATH.
  "${{SHELL:-/bin/sh}}" -ilc 'claude auth login "$@"' claude-login{args}
fi
status=$?
echo
if [ "$status" -eq 0 ]; then
  printf '  \033[32mSigned in.\033[0m Claude Switch saves this account automatically.\n'
else
  printf '  Sign-in did not finish (exit %s). Retry from Claude Switch.\n' "$status"
fi
printf '\n  Press Enter to close this window. '
read _ 2>/dev/null
"#
    )
}

pub fn open_login(email: Option<&str>) -> Res<()> {
    let dir = paths::app_dir();
    util::ensure_private_dir(&dir)?;
    let fail = "Could not open a terminal. Run `claude auth login` yourself; Claude Switch will pick it up.";

    #[cfg(target_os = "macos")]
    {
        let path = dir.join("sign-in.command");
        util::atomic_write(&path, script(email).as_bytes(), 0o700)?;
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
        let path = dir.join("sign-in.sh");
        util::atomic_write(&path, script(email).as_bytes(), 0o700)?;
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
