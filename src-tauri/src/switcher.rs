//! Account switching.
//!
//! A switch swaps two things and nothing else: the OAuth login Claude Code
//! reads (Keychain on macOS, ~/.claude/.credentials.json on Linux) and the
//! `oauthAccount` block in ~/.claude.json. Settings, history, projects, MCP
//! servers and plugins stay shared between accounts.
//!
//! Claude Code rotates refresh tokens, so before the live login is replaced
//! the freshest copy is written back to the account it belongs to. While an
//! account is active, a background sync keeps its saved copy current too.

use crate::focus::Focus;
use crate::live;
use crate::sessions;
use crate::store::{Profile, Settings, Store};
use crate::util::{self, Res};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub struct PendingLogin {
    pub previous: Option<String>,
    pub email: Option<String>,
}

pub struct Core {
    pub store: Store,
    pub pending_login: Option<PendingLogin>,
    pub highlight: Option<String>,
    /// (account id, credentials hash) seen on the previous sync tick.
    pending_sync: Option<(String, String)>,
    /// (account id, credentials hash) seen on the previous login poll.
    login_seen: Option<(String, String)>,
    /// Accounts removed while active: not auto-saved again this session.
    ignored: HashSet<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProfileView {
    pub id: String,
    pub label: String,
    pub email: String,
    pub org: Option<String>,
    pub plan: Option<String>,
    pub color: u8,
    pub initials: String,
    pub active: bool,
    pub expires_in_days: Option<i64>,
    pub expired: bool,
    pub folders: usize,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CurrentView {
    pub email: String,
    pub org: Option<String>,
    pub plan: Option<String>,
    pub suggested_label: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct UiState {
    pub profiles: Vec<ProfileView>,
    pub active_id: Option<String>,
    pub current: Option<CurrentView>,
    pub pending_login: bool,
    pub pending_email: Option<String>,
    pub highlight: Option<String>,
    pub settings: Settings,
    pub launch_at_login: bool,
    pub platform: &'static str,
    pub version: &'static str,
    pub claude_found: bool,
    pub shell_integration: bool,
    pub terminals: Vec<crate::terminal::TerminalChoice>,
    /// Account used in the focused terminal tab, when it differs by folder or window.
    pub terminal_account: Option<String>,
    /// The user declined letting the app query their terminal.
    pub terminal_not_allowed: bool,
    /// Display form of the start folder, e.g. "~/projects" or "Home".
    pub start_folder: String,
    pub error: Option<String>,
}

#[derive(PartialEq, Clone, Debug)]
pub struct TrayItem {
    pub id: String,
    pub label: String,
    pub email: String,
    pub active: bool,
    /// Used by the focused terminal tab (and not the menu bar account).
    pub in_terminal: bool,
}

#[derive(PartialEq, Clone, Debug, Default)]
pub struct TrayModel {
    pub items: Vec<TrayItem>,
    pub unsaved_email: Option<String>,
    pub title: Option<String>,
    pub tooltip: String,
    pub pending: bool,
}

/// Stable id for an account in an organization. The same email can belong to
/// a personal org and a work org; Claude Code treats those as two logins.
pub fn identity(oauth: &Value) -> Option<(String, String, String)> {
    let account = oauth.get("accountUuid")?.as_str()?;
    let org = oauth
        .get("organizationUuid")
        .and_then(Value::as_str)
        .unwrap_or("");
    let id = util::sha256_hex(format!("{account}:{org}").as_bytes())[..12].to_string();
    Some((id, account.to_string(), org.to_string()))
}

fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

struct CredMeta {
    expires_at: Option<i64>,
    refresh_expires_at: Option<i64>,
    subscription_type: Option<String>,
}

fn cred_meta(creds: &str) -> CredMeta {
    let v: Value = serde_json::from_str(creds).unwrap_or(Value::Null);
    let o = v.get("claudeAiOauth").unwrap_or(&Value::Null);
    CredMeta {
        expires_at: o.get("expiresAt").and_then(Value::as_i64),
        refresh_expires_at: o.get("refreshTokenExpiresAt").and_then(Value::as_i64),
        subscription_type: str_field(o, "subscriptionType"),
    }
}

/// Access-token expiry of a stored login (0 when unknown).
fn expires(creds: &str) -> i64 {
    cred_meta(creds).expires_at.unwrap_or(0)
}

fn org_name(oauth: &Value) -> Option<String> {
    let name = str_field(oauth, "organizationName")?;
    let email = str_field(oauth, "emailAddress").unwrap_or_default();
    // Personal accounts get an auto-named org such as "me@x.com's Organization".
    if name.ends_with("'s Organization") || (!email.is_empty() && name.contains(&email)) {
        None
    } else {
        Some(name)
    }
}

fn title_case(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn plan_name(oauth: &Value, subscription_type: Option<&str>) -> Option<String> {
    str_field(oauth, "planDisplayName").or_else(|| subscription_type.map(title_case))
}

fn suggest_label(oauth: &Value) -> String {
    org_name(oauth).unwrap_or_else(|| "Personal".into())
}

fn initials(label: &str) -> String {
    let words: Vec<&str> = label.split_whitespace().collect();
    let pick = |w: &str| w.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    match words.as_slice() {
        [] => "?".into(),
        [one] => pick(one),
        [a, b, ..] => pick(a) + &pick(b),
    }
}

fn clean_label(label: &str) -> Res<String> {
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    if label.is_empty() {
        return Err("Name cannot be empty".into());
    }
    Ok(label.chars().take(32).collect())
}

impl Core {
    pub fn new() -> Self {
        Self {
            store: Store::load(),
            pending_login: None,
            highlight: None,
            pending_sync: None,
            login_seen: None,
            ignored: HashSet::new(),
        }
    }

    /// The account Claude Code is signed in to, per ~/.claude.json.
    pub fn live_identity() -> Res<Option<(String, Value)>> {
        Ok(live::read_oauth_account()?.and_then(|o| identity(&o).map(|(id, _, _)| (id, o))))
    }

    fn unique_label(&self, base: &str) -> String {
        let taken = |l: &str| self.store.data.profiles.iter().any(|p| p.label.eq_ignore_ascii_case(l));
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|n| format!("{base} {n}")).find(|l| !taken(l)).unwrap()
    }

    pub fn ui_state(&self) -> UiState {
        let mut error = None;
        let live = Self::live_identity().unwrap_or_else(|e| {
            error = Some(e);
            None
        });
        let active_id = live.as_ref().map(|(id, _)| id.clone());
        let now = util::now_ms();
        let profiles = self
            .store
            .data
            .profiles
            .iter()
            .map(|p| {
                let active = active_id.as_deref() == Some(p.id.as_str());
                let (expires_in_days, expired) = match (active, p.refresh_expires_at) {
                    (false, Some(t)) => (Some((t - now).div_euclid(86_400_000)), t <= now),
                    _ => (None, false),
                };
                ProfileView {
                    id: p.id.clone(),
                    label: p.label.clone(),
                    email: p.email.clone(),
                    org: org_name(&p.oauth_account),
                    plan: plan_name(&p.oauth_account, p.subscription_type.as_deref()),
                    color: p.color,
                    initials: initials(&p.label),
                    active,
                    expires_in_days,
                    expired,
                    folders: live_folders(p).len(),
                }
            })
            .collect();
        let current = live.as_ref().and_then(|(id, oauth)| {
            if self.store.get(id).is_some() {
                return None;
            }
            Some(CurrentView {
                email: str_field(oauth, "emailAddress").unwrap_or_default(),
                org: org_name(oauth),
                plan: plan_name(oauth, None),
                suggested_label: self.unique_label(&suggest_label(oauth)),
            })
        });
        UiState {
            profiles,
            active_id,
            current,
            pending_login: self.pending_login.is_some(),
            pending_email: self.pending_login.as_ref().and_then(|p| p.email.clone()),
            highlight: self.highlight.clone(),
            settings: self.store.data.settings.clone(),
            launch_at_login: false,
            platform: if cfg!(target_os = "macos") { "macos" } else { "linux" },
            version: env!("CARGO_PKG_VERSION"),
            claude_found: crate::terminal::find_claude().is_some(),
            shell_integration: crate::shell::is_installed(),
            terminals: crate::terminal::installed(),
            terminal_account: None,
            terminal_not_allowed: false,
            start_folder: self.start_folder_display(),
            error,
        }
    }

    pub fn tray_model(&self, focus: Option<&Focus>) -> TrayModel {
        let live = Self::live_identity().ok().flatten();
        let active_id = live.as_ref().map(|(id, _)| id.as_str());
        let terminal_id = match focus {
            Some(Focus::Account(id)) if Some(id.as_str()) != active_id => Some(id.as_str()),
            _ => None,
        };
        let items: Vec<TrayItem> = self
            .store
            .data
            .profiles
            .iter()
            .map(|p| TrayItem {
                id: p.id.clone(),
                label: p.label.clone(),
                email: p.email.clone(),
                active: active_id == Some(p.id.as_str()),
                in_terminal: terminal_id == Some(p.id.as_str()),
            })
            .collect();
        let active = items.iter().find(|i| i.active);
        let unsaved_email = live
            .as_ref()
            .filter(|(id, _)| self.store.get(id).is_none())
            .map(|(_, o)| str_field(o, "emailAddress").unwrap_or_default());
        let (title, tooltip) = match (active, &unsaved_email, self.pending_login.is_some()) {
            (_, _, true) => (None, "Claude Switch: waiting for sign-in".to_string()),
            (Some(a), _, _) => (Some(a.label.clone()), format!("Claude Code: {} ({})", a.label, a.email)),
            (None, Some(e), _) => (None, format!("Claude Code: {e} (not saved)")),
            (None, None, _) => (None, "Claude Code: not signed in".to_string()),
        };
        // The focused terminal's own account takes the menu bar title.
        let (title, tooltip) = match items.iter().find(|i| i.in_terminal) {
            Some(t) if !self.pending_login.is_some() => (
                Some(t.label.clone()),
                format!("This terminal: {} ({}). {}", t.label, t.email, tooltip),
            ),
            _ => (title, tooltip),
        };
        TrayModel {
            items,
            unsaved_email,
            title,
            tooltip,
            pending: self.pending_login.is_some(),
        }
    }

    /// Stores a login and its account details under `id`.
    fn upsert(&mut self, id: &str, oauth: &Value, creds: &str, label: Option<String>) -> Res<()> {
        let (_, account_uuid, organization_uuid) = identity(oauth).ok_or("Account has no id")?;
        self.store.secret_set(id, creds)?;
        let meta = cred_meta(creds);
        let email = str_field(oauth, "emailAddress").unwrap_or_default();
        let now = util::now_ms();
        if let Some(p) = self.store.get_mut(id) {
            p.oauth_account = oauth.clone();
            p.email = email;
            if meta.subscription_type.is_some() {
                p.subscription_type = meta.subscription_type;
            }
            p.refresh_expires_at = meta.refresh_expires_at;
            if let Some(l) = label {
                p.label = l;
            }
        } else {
            let label = label.unwrap_or_else(|| self.unique_label(&suggest_label(oauth)));
            let color = self.store.next_color();
            self.store.data.profiles.push(Profile {
                id: id.to_string(),
                label,
                email,
                account_uuid,
                organization_uuid,
                color,
                oauth_account: oauth.clone(),
                subscription_type: meta.subscription_type,
                refresh_expires_at: meta.refresh_expires_at,
                created_at: now,
                last_used_at: Some(now),
                folders: Vec::new(),
            });
        }
        self.ignored.remove(id);
        self.store.save()?;
        // Ready for terminals and folders right away, signed in.
        if let Some(p) = self.store.get(id).cloned() {
            let _ = sessions::prepare(&p);
            let _ = self.sync_account(id);
            let _ = sessions::prepare(&p);
        }
        Ok(())
    }

    /// Saves the account Claude Code is signed in to right now.
    pub fn save_current(&mut self, label: Option<String>) -> Res<String> {
        let (id, oauth) = Self::live_identity()?.ok_or("Claude Code is not signed in")?;
        let creds = live::read_credentials()?
            .ok_or("Claude Code has no stored login. Sign in with `claude` first.")?;
        let label = label.as_deref().map(clean_label).transpose()?;
        self.upsert(&id, &oauth, &creds, label)?;
        Ok(id)
    }

    /// Copies the live login into the active account's saved copy when it is
    /// newer. With `debounce`, a change must be seen on two consecutive ticks,
    /// which skips the moment mid-login where the Keychain already holds the
    /// new account but ~/.claude.json still names the old one.
    pub fn sync_active(&mut self, debounce: bool) -> Res<()> {
        let Some((id, oauth)) = Self::live_identity()? else {
            return Ok(());
        };
        if self.store.get(&id).is_none() {
            return Ok(());
        }
        let Some(live_creds) = live::read_credentials()? else {
            return Ok(());
        };
        let stored = self.store.secret_get(&id)?;
        if stored.as_deref() == Some(live_creds.as_str()) {
            self.pending_sync = None;
            // Keep account details (plan, names) current; no secret involved.
            if let Some(p) = self.store.get_mut(&id) {
                if p.oauth_account != oauth {
                    p.oauth_account = oauth;
                    self.store.save()?;
                }
            }
            return Ok(());
        }
        if let Some(stored) = &stored {
            let (l, s) = (cred_meta(&live_creds).expires_at, cred_meta(stored).expires_at);
            if let (Some(l), Some(s)) = (l, s) {
                if l < s {
                    return Ok(()); // saved copy is newer; keep it
                }
            }
        }
        if debounce {
            let seen = (id.clone(), util::sha256_hex(live_creds.as_bytes()));
            if self.pending_sync.as_ref() != Some(&seen) {
                self.pending_sync = Some(seen);
                return Ok(());
            }
        }
        self.pending_sync = None;
        self.upsert(&id, &oauth, &live_creds, None)
    }

    /// Keeps an account's saved login and its terminal/folder copy in step:
    /// whichever is fresher (later expiry) is copied to the other. A session
    /// signed in to a different account by hand is left alone.
    pub fn sync_account(&mut self, id: &str) -> Res<()> {
        let Some(p) = self.store.get(id).cloned() else { return Ok(()) };
        let dir = sessions::dir(id);
        if !dir.is_dir() {
            return Ok(());
        }
        if sessions::signed_in_account(&dir).is_some_and(|a| a != p.account_uuid) {
            return Ok(());
        }
        let saved = self.store.secret_get(id)?;
        let session = sessions::read_login(&dir)?;
        match (&saved, &session) {
            (Some(s), Some(x)) if s == x => Ok(()),
            (Some(s), None) => sessions::write_login(&dir, s),
            (Some(s), Some(x)) => {
                if expires(x) > expires(s) {
                    self.store_login(id, x)
                } else {
                    sessions::write_login(&dir, s)
                }
            }
            (None, Some(x)) => self.store_login(id, x),
            (None, None) => Ok(()),
        }
    }

    /// Saves a newer copy of an account's login and its expiry details.
    fn store_login(&mut self, id: &str, creds: &str) -> Res<()> {
        self.store.secret_set(id, creds)?;
        let meta = cred_meta(creds);
        if let Some(p) = self.store.get_mut(id) {
            p.refresh_expires_at = meta.refresh_expires_at;
            if meta.subscription_type.is_some() {
                p.subscription_type = meta.subscription_type;
            }
        }
        self.store.save()
    }

    /// If a terminal or folder session refreshed the active account's login,
    /// hands the newer copy to the menu bar login too.
    fn push_active(&mut self) -> Res<()> {
        let Some((id, _)) = Self::live_identity()? else { return Ok(()) };
        let (Some(saved), Some(live)) = (self.store.secret_get(&id)?, live::read_credentials()?) else {
            return Ok(());
        };
        if saved != live && expires(&saved) > expires(&live) {
            live::write_credentials(&saved)?;
        }
        Ok(())
    }

    /// The 30-second sync: menu bar login → saved copy, saved copies ↔
    /// terminal/folder copies, and back to the menu bar login when a session
    /// refreshed it. Every place then holds the newest login.
    pub fn sync_all(&mut self) {
        let _ = self.sync_active(true);
        let ids: Vec<String> = self.store.data.profiles.iter().map(|p| p.id.clone()).collect();
        for id in &ids {
            let _ = self.sync_account(id);
        }
        let _ = self.push_active();
    }

    pub fn switch_to(&mut self, id: &str) -> Res<()> {
        // A terminal or folder session may hold a newer login for the target.
        let _ = self.sync_account(id);
        let target = self.store.get(id).cloned().ok_or("That account is no longer saved")?;
        let secret = self.store.secret_get(id)?.ok_or_else(|| {
            format!("No saved login for {}. Use “Sign in again”.", target.label)
        })?;

        if let Some((current, _)) = Self::live_identity()? {
            if current == id && live::read_credentials()?.is_some() {
                return Ok(());
            }
            if current != id {
                if self.store.get(&current).is_some() {
                    self.sync_active(false)?;
                } else if !self.ignored.contains(&current) && live::read_credentials()?.is_some() {
                    // Never drop a login the user has not saved yet.
                    self.save_current(None)?;
                }
            }
        }

        let previous = live::read_credentials()?;
        live::write_credentials(&secret)?;
        if let Err(e) = live::set_oauth_account(Some(&target.oauth_account)) {
            let _ = match &previous {
                Some(p) => live::write_credentials(p),
                None => live::delete_credentials(),
            };
            return Err(e);
        }
        if let Some(p) = self.store.get_mut(id) {
            p.last_used_at = Some(util::now_ms());
        }
        let _ = self.store.save();
        self.pending_login = None;
        self.pending_sync = None;
        self.login_seen = None;
        self.highlight = None;
        Ok(())
    }

    /// Signs Claude Code out locally (saving the current login first) so a
    /// fresh `claude auth login` can add another account. The old token is
    /// only removed from Claude Code's storage, never revoked.
    pub fn begin_login(&mut self, email: Option<String>) -> Res<()> {
        if let Some(p) = &mut self.pending_login {
            p.email = email;
            return Ok(());
        }
        let mut previous = None;
        if let Some((current, _)) = Self::live_identity()? {
            if self.store.get(&current).is_some() {
                self.sync_active(false)?;
                previous = Some(current);
            } else if !self.ignored.contains(&current) && live::read_credentials()?.is_some() {
                previous = Some(self.save_current(None)?);
            }
        }
        live::delete_credentials()?;
        live::set_oauth_account(None)?;
        self.pending_login = Some(PendingLogin { previous, email });
        self.login_seen = None;
        self.highlight = None;
        Ok(())
    }

    pub fn cancel_login(&mut self) -> Res<()> {
        let Some(pending) = self.pending_login.take() else {
            return Ok(());
        };
        self.login_seen = None;
        match pending.previous {
            Some(prev) if self.store.get(&prev).is_some() => self.switch_to(&prev),
            _ => Ok(()),
        }
    }

    /// Called every couple of seconds while a sign-in is pending. Returns the
    /// account id once the new login has settled and been saved.
    pub fn poll_login(&mut self) -> Res<Option<String>> {
        if self.pending_login.is_none() {
            return Ok(None);
        }
        let Some((id, oauth)) = Self::live_identity()? else {
            return Ok(None);
        };
        let Some(creds) = live::read_credentials()? else {
            return Ok(None);
        };
        let seen = (id.clone(), util::sha256_hex(creds.as_bytes()));
        if self.login_seen.as_ref() != Some(&seen) {
            self.login_seen = Some(seen);
            return Ok(None);
        }
        self.upsert(&id, &oauth, &creds, None)?;
        if let Some(p) = self.store.get_mut(&id) {
            p.last_used_at = Some(util::now_ms());
        }
        let _ = self.store.save();
        self.pending_login = None;
        self.login_seen = None;
        self.highlight = Some(id.clone());
        Ok(Some(id))
    }

    pub fn rename(&mut self, id: &str, label: &str) -> Res<()> {
        let label = clean_label(label)?;
        let p = self.store.get_mut(id).ok_or("That account is no longer saved")?;
        p.label = label;
        if self.highlight.as_deref() == Some(id) {
            self.highlight = None;
        }
        self.store.save()
    }

    pub fn remove(&mut self, id: &str) -> Res<()> {
        let Some(profile) = self.store.get(id).cloned() else {
            return Ok(());
        };
        self.store.secret_delete(id)?;
        sessions::remove(&profile);
        self.store.data.profiles.retain(|p| p.id != id);
        if Self::live_identity().ok().flatten().map(|(a, _)| a).as_deref() == Some(id) {
            self.ignored.insert(id.to_string());
        }
        if self.highlight.as_deref() == Some(id) {
            self.highlight = None;
        }
        self.store.save()
    }

    pub fn clear_highlight(&mut self) {
        self.highlight = None;
    }

    pub fn set_show_label(&mut self, show: bool) -> Res<()> {
        self.store.data.settings.show_label_in_tray = show;
        self.store.save()
    }

    pub fn label_of(&self, id: &str) -> Option<String> {
        self.store.get(id).map(|p| p.label.clone())
    }

    pub fn terminal_prefs(&self) -> crate::terminal::Prefs {
        let s = &self.store.data.settings;
        crate::terminal::Prefs {
            app: s.terminal.clone(),
            start: s.start_folder.as_ref().map(PathBuf::from),
        }
    }

    pub fn start_folder_display(&self) -> String {
        let start = self.terminal_prefs().start_dir();
        if start == crate::paths::home() {
            "Home".into()
        } else {
            sessions::display_path(&start.to_string_lossy())
        }
    }

    pub fn set_follow_terminal(&mut self, follow: bool) -> Res<()> {
        self.store.data.settings.follow_terminal = follow;
        self.store.save()
    }

    pub fn set_terminal(&mut self, app: Option<String>) -> Res<()> {
        self.store.data.settings.terminal = app.filter(|a| !a.is_empty());
        self.store.save()
    }

    pub fn set_start_folder(&mut self, folder: Option<&Path>) -> Res<()> {
        self.store.data.settings.start_folder = match folder {
            Some(f) => Some(
                f.canonicalize()
                    .map_err(|e| format!("Could not open {}: {e}", f.display()))?
                    .to_string_lossy()
                    .to_string(),
            ),
            None => None,
        };
        self.store.save()
    }

    /// Prepares the account's own Claude Code dir, signed in with the
    /// account's saved login. Returns the account, the dir and whether it
    /// still needs a sign-in (only when no login was ever saved).
    pub fn open_session(&mut self, id: &str) -> Res<(Profile, PathBuf, bool)> {
        let p = self.store.get(id).cloned().ok_or("That account is no longer saved")?;
        sessions::prepare(&p)?;
        let _ = self.active_first_sync(id);
        let _ = self.sync_account(id);
        let dir = sessions::prepare(&p)?;
        let needs_login = !sessions::has_login(&dir);
        Ok((p, dir, needs_login))
    }

    /// Before copying an account's login elsewhere, make sure the saved copy
    /// has the newest token if that account is the menu bar one.
    fn active_first_sync(&mut self, id: &str) -> Res<()> {
        if Self::live_identity()?.is_some_and(|(active, _)| active == id) {
            self.sync_active(false)?;
        }
        Ok(())
    }

    /// Marks a folder so Claude Code uses this account there.
    pub fn bind_folder(&mut self, id: &str, folder: &Path) -> Res<(Profile, PathBuf, bool)> {
        let folder = folder
            .canonicalize()
            .map_err(|e| format!("Could not open {}: {e}", folder.display()))?;
        let key = folder.to_string_lossy().to_string();
        let p = self.store.get(id).cloned().ok_or("That account is no longer saved")?;
        sessions::bind(&p, &folder)?;
        for other in &mut self.store.data.profiles {
            other.folders.retain(|f| f != &key);
        }
        if let Some(p) = self.store.get_mut(id) {
            p.folders.push(key);
        }
        self.store.save()?;
        self.open_session(id)
    }

    pub fn unbind_folder(&mut self, id: &str, folder: &str) -> Res<()> {
        sessions::unbind(Path::new(folder), id)?;
        if let Some(p) = self.store.get_mut(id) {
            p.folders.retain(|f| f != folder);
        }
        self.store.save()
    }

    /// Folders whose marker still names this account.
    pub fn folders_of(&self, id: &str) -> Vec<String> {
        self.store.get(id).map(live_folders).unwrap_or_default()
    }

    /// Keeps each account's sign-in reminder for the shell hook current.
    pub fn refresh_login_flags(&self) {
        for p in &self.store.data.profiles {
            sessions::refresh_login_flag(&p.id);
        }
    }

    /// Prepares every account's session dir (so hand-written markers work
    /// right away), rewrites the account map for the shell hook, and forgets
    /// folders whose marker was deleted or changed.
    pub fn refresh_sessions(&mut self) {
        let mut changed = false;
        for p in &mut self.store.data.profiles {
            let live = live_folders(p);
            if live.len() != p.folders.len() {
                p.folders = live;
                changed = true;
            }
            let _ = sessions::prepare(p);
        }
        if changed {
            let _ = self.store.save();
        } else {
            let _ = self.store.write_account_map();
        }
        // Sign every session in with its account's saved login.
        let ids: Vec<String> = self.store.data.profiles.iter().map(|p| p.id.clone()).collect();
        for id in &ids {
            let _ = self.sync_account(id);
            if let Some(p) = self.store.get(id) {
                let _ = sessions::prepare(p);
            }
        }
    }
}

fn live_folders(p: &Profile) -> Vec<String> {
    p.folders
        .iter()
        .filter(|f| sessions::bound_id(Path::new(f)).as_deref() == Some(p.id.as_str()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn identity_depends_on_org() {
        let a = json!({"accountUuid": "u1", "organizationUuid": "o1"});
        let b = json!({"accountUuid": "u1", "organizationUuid": "o2"});
        assert_ne!(identity(&a).unwrap().0, identity(&b).unwrap().0);
        assert_eq!(identity(&a).unwrap().0.len(), 12);
        assert!(identity(&json!({"emailAddress": "x"})).is_none());
    }

    #[test]
    fn personal_org_names_are_hidden() {
        let p = json!({"emailAddress": "me@x.com", "organizationName": "me@x.com's Organization"});
        assert_eq!(org_name(&p), None);
        let w = json!({"emailAddress": "me@corp.com", "organizationName": "Acme"});
        assert_eq!(org_name(&w).as_deref(), Some("Acme"));
        assert_eq!(suggest_label(&w), "Acme");
        assert_eq!(suggest_label(&p), "Personal");
    }

    #[test]
    fn labels_and_initials() {
        assert_eq!(clean_label("  my   work  ").unwrap(), "my work");
        assert!(clean_label("   ").is_err());
        assert_eq!(initials("Work"), "W");
        assert_eq!(initials("side project"), "SP");
    }

    #[test]
    fn credential_metadata() {
        let m = cred_meta(r#"{"claudeAiOauth":{"expiresAt":5,"refreshTokenExpiresAt":9,"subscriptionType":"max"}}"#);
        assert_eq!(m.expires_at, Some(5));
        assert_eq!(m.refresh_expires_at, Some(9));
        assert_eq!(m.subscription_type.as_deref(), Some("max"));
    }
}
