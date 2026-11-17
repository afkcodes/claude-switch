//! The login Claude Code is using right now: its OAuth credentials and the
//! `oauthAccount` block of `~/.claude.json`.

use crate::paths;
use crate::util::{self, Res};
use serde_json::{Map, Value};
use std::fs;
use std::io::ErrorKind;

#[cfg(target_os = "macos")]
fn live_service() -> String {
    crate::keychain::svc("Claude Code-credentials")
}

pub fn read_credentials() -> Res<Option<String>> {
    #[cfg(target_os = "macos")]
    {
        if let Some(v) = crate::keychain::read(&live_service(), None)? {
            if !v.trim().is_empty() {
                return Ok(Some(v));
            }
        }
    }
    match fs::read_to_string(paths::credentials_file()) {
        Ok(s) if !s.trim().is_empty() => Ok(Some(s.trim_end().to_string())),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Could not read Claude credentials: {e}")),
    }
}

pub fn write_credentials(value: &str) -> Res<()> {
    let file = util::resolve_link(&paths::credentials_file());
    #[cfg(target_os = "macos")]
    {
        let service = live_service();
        let account = crate::keychain::account_of(&service).unwrap_or_else(util::username);
        crate::keychain::write(&service, &account, value)?;
        // Keep Claude Code's plaintext fallback consistent if it exists.
        if file.exists() {
            util::atomic_write(&file, value.as_bytes(), 0o600)?;
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        util::ensure_private_dir(&paths::claude_dir())?;
        util::atomic_write(&file, value.as_bytes(), 0o600)
    }
}

pub fn delete_credentials() -> Res<()> {
    #[cfg(target_os = "macos")]
    crate::keychain::delete(&live_service(), None)?;
    match fs::remove_file(util::resolve_link(&paths::credentials_file())) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not remove Claude credentials: {e}")),
    }
}

fn read_claude_json() -> Res<Option<Map<String, Value>>> {
    let text = match fs::read_to_string(paths::claude_json()) {
        Ok(t) => t,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Could not read ~/.claude.json: {e}")),
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => Ok(Some(m)),
        Ok(_) => Err("~/.claude.json is not a JSON object".into()),
        Err(e) => Err(format!("~/.claude.json is not valid JSON: {e}")),
    }
}

/// The signed-in account as Claude Code recorded it, if any.
pub fn read_oauth_account() -> Res<Option<Value>> {
    Ok(read_claude_json()?
        .and_then(|mut m| m.shift_remove("oauthAccount"))
        .filter(|v| v.get("accountUuid").and_then(Value::as_str).is_some()))
}

/// Replaces (or removes) `oauthAccount`, keeping every other key and the
/// key order intact.
pub fn set_oauth_account(account: Option<&Value>) -> Res<()> {
    let path = util::resolve_link(&paths::claude_json());
    let mut root = read_claude_json()?.unwrap_or_default();
    match account {
        Some(a) => {
            root.insert("oauthAccount".into(), a.clone());
        }
        None => {
            if root.shift_remove("oauthAccount").is_none() {
                return Ok(());
            }
        }
    }
    let text = serde_json::to_string_pretty(&Value::Object(root)).map_err(|e| e.to_string())?;
    let mode = util::file_mode(&path).unwrap_or(0o600);
    util::atomic_write(&path, text.as_bytes(), mode)
}

/// Cheap change detector for the background watcher.
pub fn fingerprint() -> (Option<std::time::SystemTime>, Option<std::time::SystemTime>) {
    let m = |p: std::path::PathBuf| fs::metadata(p).and_then(|m| m.modified()).ok();
    (m(paths::claude_json()), m(paths::credentials_file()))
}
