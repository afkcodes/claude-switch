//! Saved accounts. Metadata (labels, emails) lives in `profiles.json`;
//! each account's login lives in the Keychain on macOS, or in a 0600 file on
//! Linux (the same protection Claude Code itself uses there).

use crate::paths;
use crate::util::{self, Res};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
#[cfg(not(target_os = "macos"))]
use std::io::ErrorKind;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
fn secret_service() -> String {
    crate::keychain::svc("Claude Switch")
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub label: String,
    pub email: String,
    pub account_uuid: String,
    #[serde(default)]
    pub organization_uuid: String,
    #[serde(default)]
    pub color: u8,
    /// Snapshot of `oauthAccount` from `~/.claude.json`.
    pub oauth_account: Value,
    #[serde(default)]
    pub subscription_type: Option<String>,
    #[serde(default)]
    pub refresh_expires_at: Option<i64>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub last_used_at: Option<i64>,
    /// Folders marked with `.claude-account` for this account.
    #[serde(default)]
    pub folders: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default = "yes")]
    pub show_label_in_tray: bool,
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self { show_label_in_tray: true }
    }
}

#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Data {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub settings: Settings,
}

pub struct Store {
    pub data: Data,
}

fn data_file() -> PathBuf {
    paths::app_dir().join("profiles.json")
}

#[cfg(not(target_os = "macos"))]
fn secret_file(id: &str) -> PathBuf {
    paths::app_dir().join("credentials").join(format!("{id}.json"))
}

fn valid_id(id: &str) -> Res<()> {
    if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        Ok(())
    } else {
        Err("invalid account id".into())
    }
}

impl Store {
    pub fn load() -> Self {
        let data = fs::read_to_string(data_file())
            .ok()
            .and_then(|t| serde_json::from_str::<Data>(&t).ok())
            .unwrap_or_default();
        Self { data }
    }

    pub fn save(&self) -> Res<()> {
        util::ensure_private_dir(&paths::app_dir())?;
        let mut data = serde_json::to_vec_pretty(&self.data).map_err(|e| e.to_string())?;
        data.push(b'\n');
        util::atomic_write(&data_file(), &data, 0o600)
    }

    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.data.profiles.iter().find(|p| p.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Profile> {
        self.data.profiles.iter_mut().find(|p| p.id == id)
    }

    pub fn next_color(&self) -> u8 {
        (0..8u8)
            .find(|c| !self.data.profiles.iter().any(|p| p.color == *c))
            .unwrap_or((self.data.profiles.len() % 8) as u8)
    }

    pub fn secret_get(&self, id: &str) -> Res<Option<String>> {
        valid_id(id)?;
        #[cfg(target_os = "macos")]
        {
            crate::keychain::read(&secret_service(), Some(id))
        }
        #[cfg(not(target_os = "macos"))]
        {
            match fs::read_to_string(secret_file(id)) {
                Ok(s) => Ok(Some(s)),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
                Err(e) => Err(format!("Could not read saved login: {e}")),
            }
        }
    }

    pub fn secret_set(&self, id: &str, value: &str) -> Res<()> {
        valid_id(id)?;
        #[cfg(target_os = "macos")]
        {
            crate::keychain::write(&secret_service(), id, value)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let file = secret_file(id);
            util::ensure_private_dir(&paths::app_dir())?;
            util::ensure_private_dir(file.parent().unwrap())?;
            util::atomic_write(&file, value.as_bytes(), 0o600)
        }
    }

    pub fn secret_delete(&self, id: &str) -> Res<()> {
        valid_id(id)?;
        #[cfg(target_os = "macos")]
        {
            crate::keychain::delete(&secret_service(), Some(id))
        }
        #[cfg(not(target_os = "macos"))]
        {
            match fs::remove_file(secret_file(id)) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("Could not remove saved login: {e}")),
            }
        }
    }
}
