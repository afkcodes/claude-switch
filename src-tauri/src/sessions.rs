//! Per-account Claude Code config dirs, so one account can run in a single
//! terminal window (or in marked folders) while everything else uses the
//! account picked in the menu bar.
//!
//! Each dir (`~/.claude-switch/sessions/<id>`) mirrors `~/.claude`: every entry
//! is a symlink back to the main one (settings, CLAUDE.md, agents, skills,
//! plugins, history), except the login and `.claude.json`, which Claude Code
//! keeps per `CLAUDE_CONFIG_DIR`. Each dir signs in once on its own, so its
//! tokens are an independent grant and never race the menu bar login.

use crate::paths;
use crate::store::Profile;
use crate::util::{self, Res};
use serde_json::{Map, Value};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// File that marks a folder (and everything below it) for one account.
pub const MARKER: &str = ".claude-account";

/// Entries of ~/.claude that each session keeps to itself.
const PRIVATE: &[&str] = &[".credentials.json", ".claude.json", "backups", ".DS_Store"];

pub fn dir(id: &str) -> PathBuf {
    paths::switch_home().join("sessions").join(id)
}

/// Keychain service Claude Code uses for a `CLAUDE_CONFIG_DIR`: the prefix
/// plus the first 8 hex chars of the SHA-256 of the exact path text.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn keychain_service(dir: &Path) -> String {
    let hash = util::sha256_hex(dir.to_string_lossy().as_bytes());
    format!("Claude Code-credentials-{}", &hash[..8])
}

/// Whether Claude Code has a login stored for this config dir.
pub fn has_login(dir: &Path) -> bool {
    #[cfg(target_os = "macos")]
    if crate::keychain::exists(&crate::keychain::svc(&keychain_service(dir))) {
        return true;
    }
    dir.join(".credentials.json").is_file()
}

/// The login stored for this config dir, if any.
pub fn read_login(dir: &Path) -> Res<Option<String>> {
    #[cfg(target_os = "macos")]
    if let Some(v) = crate::keychain::read(&crate::keychain::svc(&keychain_service(dir)), None)? {
        if !v.trim().is_empty() {
            return Ok(Some(v));
        }
    }
    match fs::read_to_string(dir.join(".credentials.json")) {
        Ok(s) if !s.trim().is_empty() => Ok(Some(s.trim_end().to_string())),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Could not read session login: {e}")),
    }
}

/// Stores a login for this config dir where Claude Code looks for it.
pub fn write_login(dir: &Path, value: &str) -> Res<()> {
    #[cfg(target_os = "macos")]
    {
        crate::keychain::write(&crate::keychain::svc(&keychain_service(dir)), &util::username(), value)
    }
    #[cfg(not(target_os = "macos"))]
    {
        util::ensure_private_dir(dir)?;
        util::atomic_write(&dir.join(".credentials.json"), value.as_bytes(), 0o600)
    }
}

/// The account a session dir says it is signed in to (`oauthAccount` in its
/// `.claude.json`), if it recorded one.
pub fn signed_in_account(dir: &Path) -> Option<String> {
    read_object(&dir.join(".claude.json"))
        .get("oauthAccount")
        .and_then(|o| o.get("accountUuid"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// Finds the nearest `.claude-account` at or above `start` and returns the
/// account it names (by id, name or email, any case), like the shell hook.
pub fn resolve_marker(start: &Path, profiles: &[Profile]) -> Option<String> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        if let Ok(text) = fs::read_to_string(d.join(MARKER)) {
            let want = text
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with('#'))?
                .to_lowercase();
            return profiles
                .iter()
                .find(|p| p.id == want || p.label.to_lowercase() == want || p.email.to_lowercase() == want)
                .map(|p| p.id.clone());
        }
        dir = d.parent();
    }
    None
}

fn read_object(path: &Path) -> Map<String, Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default()
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

/// Creates or refreshes an account's session dir and returns its path.
pub fn prepare(p: &Profile) -> Res<PathBuf> {
    let d = dir(&p.id);
    util::ensure_private_dir(&d)?;
    util::ensure_private_dir(&paths::switch_home().join("tty"))?;

    // Drop links whose target is gone, then link anything new.
    if let Ok(entries) = fs::read_dir(&d) {
        for e in entries.flatten() {
            let path = e.path();
            if is_symlink(&path) && !path.exists() {
                let _ = fs::remove_file(&path);
            }
        }
    }
    if let Ok(entries) = fs::read_dir(paths::claude_dir()) {
        for e in entries.flatten() {
            let name = e.file_name();
            if PRIVATE.contains(&name.to_string_lossy().as_ref()) {
                continue;
            }
            let link = d.join(&name);
            if fs::symlink_metadata(&link).is_err() {
                let _ = std::os::unix::fs::symlink(e.path(), &link);
            }
        }
    }

    let logged_in = has_login(&d);
    set_login_flag(&d, logged_in);
    write_config(p, &d, logged_in)?;
    Ok(d)
}

/// `.needs-login` tells the shell hook to remind the user to sign in the
/// first time `claude` runs with this account.
fn set_login_flag(d: &Path, logged_in: bool) {
    let flag = d.join(".needs-login");
    if logged_in {
        let _ = fs::remove_file(flag);
    } else if !flag.exists() {
        let _ = fs::write(flag, "");
    }
}

/// Updates the sign-in reminder for an existing session dir.
pub fn refresh_login_flag(id: &str) {
    let d = dir(id);
    if d.is_dir() {
        set_login_flag(&d, has_login(&d));
    }
}

/// The session's `.claude.json`: a copy of the main one (MCP servers, project
/// settings, preferences) with this account's identity, keeping project
/// entries first recorded in the session (such as folder trust).
fn write_config(p: &Profile, d: &Path, logged_in: bool) -> Res<()> {
    let path = d.join(".claude.json");
    let own = read_object(&path);
    let mut cfg = read_object(&paths::claude_json());

    let own_account = own
        .get("oauthAccount")
        .filter(|v| v.get("accountUuid").and_then(Value::as_str).is_some())
        .cloned();
    if logged_in {
        cfg.insert("oauthAccount".into(), own_account.unwrap_or_else(|| p.oauth_account.clone()));
    } else {
        cfg.shift_remove("oauthAccount");
    }

    if let Some(Value::Object(own_projects)) = own.get("projects") {
        let projects = cfg
            .entry("projects")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(all) = projects {
            for (k, v) in own_projects {
                if !all.contains_key(k) {
                    all.insert(k.clone(), v.clone());
                }
            }
        }
    }

    let text = serde_json::to_string_pretty(&Value::Object(cfg)).map_err(|e| e.to_string())?;
    util::atomic_write(&path, text.as_bytes(), 0o600)
}

/// Deletes an account's session dir and its login. Symlinks inside are
/// removed, never followed, so the main ~/.claude is untouched.
pub fn remove(p: &Profile) {
    for f in &p.folders {
        let _ = unbind(Path::new(f), &p.id);
    }
    let d = dir(&p.id);
    #[cfg(target_os = "macos")]
    let _ = crate::keychain::delete(&crate::keychain::svc(&keychain_service(&d)), None);
    let _ = fs::remove_dir_all(&d);
}

/// The account id a folder's marker names, if any.
pub fn bound_id(folder: &Path) -> Option<String> {
    let text = fs::read_to_string(folder.join(MARKER)).ok()?;
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .filter(|l| l.len() == 12 && l.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()))
        .map(str::to_string)
}

pub fn bind(p: &Profile, folder: &Path) -> Res<()> {
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let label = p.label.replace(['\n', '\r'], " ");
    let text = format!(
        "# Claude Switch: Claude Code in this folder (and below) uses the account \"{label}\".\n\
         # Delete this file, or use the app, to stop. Fine to add to .gitignore.\n{}\n",
        p.id
    );
    util::atomic_write(&folder.join(MARKER), text.as_bytes(), 0o644)
}

/// Removes a folder's marker if it still names this account.
pub fn unbind(folder: &Path, id: &str) -> Res<()> {
    if bound_id(folder).as_deref() != Some(id) {
        return Ok(());
    }
    match fs::remove_file(folder.join(MARKER)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not remove {}: {e}", folder.join(MARKER).display())),
    }
}

/// `~/code/api` style path for menus.
pub fn display_path(path: &str) -> String {
    let home = paths::home();
    let home = home.to_string_lossy();
    match path.strip_prefix(home.as_ref()) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keychain_service_matches_claude_code() {
        // Same vector csw verifies against Claude Code.
        assert_eq!(keychain_service(Path::new("/Users/m/.claude.me")), "Claude Code-credentials-356779c5");
        assert_ne!(
            keychain_service(Path::new("/Users/m/.claude.me")),
            keychain_service(Path::new("/Users/m/.claude.me/"))
        );
    }
}
