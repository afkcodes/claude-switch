//! Opens terminal windows: one running `claude auth login` to add an account,
//! or one where every `claude` uses a single account (CLAUDE_CONFIG_DIR).

use crate::paths;
use crate::store::Profile;
use crate::util::{self, sh_quote, Res};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Which terminal app to use and where account windows start.
#[derive(Clone, Default)]
pub struct Prefs {
    pub app: Option<String>,
    pub start: Option<PathBuf>,
}

impl Prefs {
    pub fn start_dir(&self) -> PathBuf {
        self.start.clone().filter(|p| p.is_dir()).unwrap_or_else(paths::home)
    }
}

#[derive(Serialize, Clone)]
pub struct TerminalChoice {
    pub id: String,
    pub name: String,
}

/// Terminals that open `.command` scripts in a new window: (bundle id, name, app).
#[cfg(target_os = "macos")]
const KNOWN: &[(&str, &str, &str)] = &[
    ("com.mitchellh.ghostty", "Ghostty", "Ghostty.app"),
    ("com.googlecode.iterm2", "iTerm", "iTerm.app"),
    ("com.apple.Terminal", "Terminal", "Terminal.app"),
];

/// Linux terminals and how each takes a command to run.
#[cfg(not(target_os = "macos"))]
const KNOWN: &[(&str, &str, &[&str])] = &[
    ("ghostty", "Ghostty", &["-e"]),
    ("gnome-terminal", "GNOME Terminal", &["--"]),
    ("ptyxis", "Ptyxis", &["--"]),
    ("kgx", "Console", &["-e"]),
    ("konsole", "Konsole", &["-e"]),
    ("xfce4-terminal", "Xfce Terminal", &["-x"]),
    ("mate-terminal", "MATE Terminal", &["-x"]),
    ("tilix", "Tilix", &["-e"]),
    ("kitty", "kitty", &[]),
    ("alacritty", "Alacritty", &["-e"]),
    ("wezterm", "WezTerm", &["start", "--"]),
    ("foot", "foot", &[]),
    ("xterm", "XTerm", &["-e"]),
];

#[cfg(target_os = "macos")]
fn app_installed(bundle: &str, file: &str) -> bool {
    let home = paths::home();
    let dirs = [
        PathBuf::from("/Applications"),
        PathBuf::from("/Applications/Utilities"),
        PathBuf::from("/System/Applications/Utilities"),
        home.join("Applications"),
    ];
    if dirs.iter().any(|d| d.join(file).is_dir()) {
        return true;
    }
    Command::new("/usr/bin/mdfind")
        .arg(format!("kMDItemCFBundleIdentifier == '{bundle}'"))
        .output()
        .map(|o| !o.stdout.trim_ascii().is_empty())
        .unwrap_or(false)
}

/// Installed terminals the user can pick (looked up once per run).
pub fn installed() -> Vec<TerminalChoice> {
    static CACHE: OnceLock<Vec<TerminalChoice>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            KNOWN
                .iter()
                .filter(|(id, _, _extra)| {
                    #[cfg(target_os = "macos")]
                    return app_installed(id, _extra);
                    #[cfg(not(target_os = "macos"))]
                    return util::find_in_path(id).is_some();
                })
                .map(|(id, name, _)| TerminalChoice { id: id.to_string(), name: name.to_string() })
                .collect()
        })
        .clone()
}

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
# Lets the menu bar show this window's account (same pid after exec).
_t=$(tty 2>/dev/null) && [ -d "$HOME/.claude-switch/tty" ] && printf '%s\t%s\n' "$$" "$CLAUDE_CONFIG_DIR" > "$HOME/.claude-switch/tty/${{_t##*/}}"
exec "${{SHELL:-/bin/sh}}" -il
"#,
        dir = sh_quote(&dir.to_string_lossy()),
        title = sh_quote(&format!("Claude Code · {}", p.label)),
        label = sh_quote(&p.label),
        email = sh_quote(&p.email),
    )
}

pub fn open_login(email: Option<&str>, prefs: &Prefs) -> Res<()> {
    launch("sign-in", &login_script(email), prefs)
}

/// A window where `claude` uses `p`, starting in `cwd` or the start folder.
pub fn open_account(p: &Profile, dir: &Path, needs_login: bool, cwd: Option<&Path>, prefs: &Prefs) -> Res<()> {
    let cwd = cwd.map(Path::to_path_buf).unwrap_or_else(|| prefs.start_dir());
    launch(&format!("account-{}", p.id), &account_script(p, dir, needs_login, Some(&cwd)), prefs)
}

/// Writes the script next to the app's data and opens it in a terminal.
fn launch(name: &str, script: &str, prefs: &Prefs) -> Res<()> {
    let dir = paths::app_dir().join("scripts");
    util::ensure_private_dir(&paths::app_dir())?;
    util::ensure_private_dir(&dir)?;
    let fail = "Could not open a terminal window.";

    #[cfg(target_os = "macos")]
    {
        let path = dir.join(format!("{name}.command"));
        util::atomic_write(&path, script.as_bytes(), 0o700)?;
        let mut cmd = Command::new("/usr/bin/open");
        // A chosen app opens the script; otherwise the system default does.
        if let Some(app) = prefs.app.as_deref().filter(|a| KNOWN.iter().any(|(id, _, _)| *id == *a)) {
            cmd.args(["-b", app]);
        }
        let ok = cmd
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
        // The chosen terminal first, then the system default, then the rest.
        let mut order: Vec<(&str, &[&str])> = Vec::new();
        if let Some(app) = prefs.app.as_deref() {
            if let Some((id, _, args)) = KNOWN.iter().find(|(id, _, _)| *id == app) {
                order.push((*id, *args));
            }
        }
        order.push(("x-terminal-emulator", &["-e"]));
        order.extend(KNOWN.iter().map(|(id, _, args)| (*id, *args)));
        for (bin, pre) in order {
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
