use std::path::PathBuf;

/// Debug builds can point every path at a sandbox (used by the e2e test).
/// HOME itself is left alone because `security` needs it to find the
/// login Keychain.
fn test_home() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(h) = std::env::var_os("CLAUDE_SWITCH_TEST_HOME") {
        return Some(PathBuf::from(h));
    }
    None
}

pub fn home() -> PathBuf {
    test_home()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Claude Code's config directory. The app always manages the default
/// install, so CLAUDE_CONFIG_DIR is deliberately not consulted.
pub fn claude_dir() -> PathBuf {
    home().join(".claude")
}

/// Global Claude Code config, which holds `oauthAccount`.
pub fn claude_json() -> PathBuf {
    home().join(".claude.json")
}

/// Plaintext credentials Claude Code uses on Linux (and as a macOS fallback).
pub fn credentials_file() -> PathBuf {
    claude_dir().join(".credentials.json")
}

/// Per-account Claude Code config dirs and the shell hook. Kept in the home
/// directory (no spaces in the path) because shells reference it.
pub fn switch_home() -> PathBuf {
    home().join(".claude-switch")
}

/// Where Claude Switch keeps its own data.
/// macOS: ~/Library/Application Support/claude-switch, Linux: ~/.config/claude-switch
pub fn app_dir() -> PathBuf {
    if let Some(h) = test_home() {
        return h.join(".config").join("claude-switch");
    }
    dirs::config_dir()
        .unwrap_or_else(|| home().join(".config"))
        .join("claude-switch")
}
