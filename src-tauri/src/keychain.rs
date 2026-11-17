//! macOS Keychain access through `/usr/bin/security`.
//!
//! Going through the `security` binary (rather than the Security framework)
//! matters: Claude Code creates its entry with that same tool, so its access
//! list already trusts it and no "allow access" prompt appears. Secrets are
//! written as hex over stdin (`security -i`), never as process arguments.

use crate::util::{hex, Res};
use std::io::Write;
use std::process::{Command, Stdio};

const SECURITY: &str = "/usr/bin/security";

/// Keychain service name. Debug builds honour a prefix so tests never touch
/// the real Claude Code entry.
pub fn svc(name: &str) -> String {
    #[cfg(debug_assertions)]
    if let Ok(prefix) = std::env::var("CLAUDE_SWITCH_TEST_KEYCHAIN_PREFIX") {
        return format!("{prefix}{name}");
    }
    name.to_string()
}
const NOT_FOUND: i32 = 44;
/// `security -i` silently truncates longer lines.
const MAX_LINE: usize = 4000;

pub fn read(service: &str, account: Option<&str>) -> Res<Option<String>> {
    let mut cmd = Command::new(SECURITY);
    cmd.args(["find-generic-password", "-s", service]);
    if let Some(a) = account {
        cmd.args(["-a", a]);
    }
    cmd.arg("-w");
    let out = cmd.output().map_err(|e| format!("Could not run security: {e}"))?;
    if out.status.success() {
        let mut s = String::from_utf8(out.stdout).map_err(|_| "Keychain value is not UTF-8".to_string())?;
        while s.ends_with('\n') || s.ends_with('\r') {
            s.pop();
        }
        Ok(Some(s))
    } else if out.status.code() == Some(NOT_FOUND) {
        Ok(None)
    } else {
        Err(format!(
            "Keychain read failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

pub fn exists(service: &str) -> bool {
    Command::new(SECURITY)
        .args(["find-generic-password", "-s", service])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Returns the account name of the first item with this service, if any.
pub fn account_of(service: &str) -> Option<String> {
    let out = Command::new(SECURITY)
        .args(["find-generic-password", "-s", service])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("\"acct\"<blob>=\"") {
            return rest.strip_suffix('"').map(str::to_string);
        }
    }
    None
}

fn quote(s: &str) -> Res<String> {
    if s.contains(['\n', '\r', '\0']) {
        return Err("Keychain field contains a line break".into());
    }
    Ok(format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")))
}

pub fn write(service: &str, account: &str, value: &str) -> Res<()> {
    let line = format!(
        "add-generic-password -U -a {} -s {} -X {}\n",
        quote(account)?,
        quote(service)?,
        hex(value.as_bytes())
    );
    if line.len() > MAX_LINE {
        return Err("Credential is too large to store safely in the Keychain".into());
    }
    let mut child = Command::new(SECURITY)
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not run security: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(line.as_bytes())
            .map_err(|e| format!("Keychain write failed: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("Keychain write failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Keychain write failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    match read(service, Some(account))? {
        Some(v) if v == value => Ok(()),
        _ => Err("Keychain write could not be verified".into()),
    }
}

/// Deletes every item with this service (and account, when given).
pub fn delete(service: &str, account: Option<&str>) -> Res<()> {
    for _ in 0..8 {
        let mut cmd = Command::new(SECURITY);
        cmd.args(["delete-generic-password", "-s", service]);
        if let Some(a) = account {
            cmd.args(["-a", a]);
        }
        let out = cmd
            .stdout(Stdio::null())
            .output()
            .map_err(|e| format!("Could not run security: {e}"))?;
        if out.status.code() == Some(NOT_FOUND) {
            return Ok(());
        }
        if !out.status.success() {
            return Err(format!(
                "Keychain delete failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    }
    Ok(())
}
