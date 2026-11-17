//! End-to-end switching scenario against a throwaway HOME and throwaway
//! Keychain entries (service names get a per-run prefix), so the real
//! Claude Code login is never read or written.

use crate::live;
use crate::switcher::Core;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

struct Sandbox {
    home: PathBuf,
    prefix: String,
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        for name in ["Claude Code-credentials", "Claude Switch"] {
            let _ = crate::keychain::delete(&format!("{}{name}", self.prefix), None);
        }
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn creds(tag: &str, expires_at: i64) -> String {
    format!(
        r#"{{"claudeAiOauth":{{"accessToken":"at-{tag}","refreshToken":"rt-{tag}","expiresAt":{expires_at},"refreshTokenExpiresAt":{},"scopes":["user:inference"],"subscriptionType":"max"}}}}"#,
        expires_at + 1_000_000_000
    )
}

fn oauth(account: &str, email: &str) -> Value {
    json!({
        "accountUuid": account,
        "emailAddress": email,
        "organizationUuid": format!("org-{account}"),
        "organizationName": format!("{email}'s Organization"),
        "planDisplayName": "Max"
    })
}

fn claude_json(home: &PathBuf) -> String {
    fs::read_to_string(home.join(".claude.json")).unwrap()
}

#[test]
fn full_switch_cycle() {
    let pid = std::process::id();
    let home = std::env::temp_dir().join(format!("claude-switch-e2e-{pid}"));
    fs::create_dir_all(&home).unwrap();
    let prefix = format!("claude-switch-test-{pid}-");
    std::env::set_var("CLAUDE_SWITCH_TEST_HOME", &home);
    std::env::set_var("CLAUDE_SWITCH_TEST_KEYCHAIN_PREFIX", &prefix);
    let _sandbox = Sandbox { home: home.clone(), prefix };

    // Claude Code is signed in as A, with unrelated config around it.
    let initial = format!(
        "{{\n  \"numStartups\": 3,\n  \"oauthAccount\": {},\n  \"projects\": {{\"/x\": {{\"allowedTools\": []}}}},\n  \"zLast\": 1.50\n}}",
        oauth("acc-a", "a@work.com")
    );
    fs::write(home.join(".claude.json"), initial).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(home.join(".claude.json"), fs::Permissions::from_mode(0o600)).unwrap();
    live::write_credentials(&creds("a1", 1000)).unwrap();

    let mut core = Core::new();
    let ui = core.ui_state();
    assert!(ui.profiles.is_empty());
    assert_eq!(ui.current.as_ref().unwrap().email, "a@work.com");

    // Save A.
    let id_a = core.save_current(Some("Work".into())).unwrap();
    let ui = core.ui_state();
    assert!(ui.current.is_none());
    assert_eq!(ui.active_id.as_deref(), Some(id_a.as_str()));
    assert!(ui.profiles[0].active);

    // Add B: Claude Code is signed out locally, then `claude auth login` runs.
    core.begin_login(None).unwrap();
    assert!(live::read_credentials().unwrap().is_none());
    assert!(live::read_oauth_account().unwrap().is_none());
    assert_eq!(core.store.secret_get(&id_a).unwrap().unwrap(), creds("a1", 1000));
    live::write_credentials(&creds("b1", 2000)).unwrap();
    live::set_oauth_account(Some(&oauth("acc-b", "b@home.com"))).unwrap();
    assert_eq!(core.poll_login().unwrap(), None, "first sighting is debounced");
    let id_b = core.poll_login().unwrap().expect("B is saved on the second poll");
    assert_ne!(id_a, id_b);
    assert_eq!(core.ui_state().highlight.as_deref(), Some(id_b.as_str()));
    assert_eq!(core.store.get(&id_b).unwrap().label, "Personal");

    // Switch back to A.
    core.switch_to(&id_a).unwrap();
    assert_eq!(live::read_credentials().unwrap().unwrap(), creds("a1", 1000));
    assert_eq!(live::read_oauth_account().unwrap().unwrap()["emailAddress"], "a@work.com");
    assert_eq!(core.store.secret_get(&id_b).unwrap().unwrap(), creds("b1", 2000));

    // Unrelated config, key order, number formatting and mode survive.
    let text = claude_json(&home);
    // (oauthAccount itself moves to the end after a sign-out/sign-in, as it
    // does with Claude Code's own /logout and /login.)
    let order: Vec<usize> = ["numStartups", "projects", "zLast"]
        .iter()
        .map(|k| text.find(&format!("\"{k}\"")).unwrap())
        .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "key order kept");
    assert!(text.contains("1.50"), "number text kept");
    assert!(text.contains("allowedTools"));
    let mode = fs::metadata(home.join(".claude.json")).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    // Claude refreshes A's token: the background sync picks it up after two ticks.
    live::write_credentials(&creds("a2", 5000)).unwrap();
    core.sync_active(true).unwrap();
    assert_eq!(core.store.secret_get(&id_a).unwrap().unwrap(), creds("a1", 1000));
    core.sync_active(true).unwrap();
    assert_eq!(core.store.secret_get(&id_a).unwrap().unwrap(), creds("a2", 5000));

    // An older live token never replaces a newer saved one.
    live::write_credentials(&creds("a0", 10)).unwrap();
    core.sync_active(false).unwrap();
    assert_eq!(core.store.secret_get(&id_a).unwrap().unwrap(), creds("a2", 5000));

    // Switching away saves the freshest A first.
    live::write_credentials(&creds("a3", 6000)).unwrap();
    core.switch_to(&id_b).unwrap();
    assert_eq!(core.store.secret_get(&id_a).unwrap().unwrap(), creds("a3", 6000));
    assert_eq!(live::read_credentials().unwrap().unwrap(), creds("b1", 2000));
    assert_eq!(live::read_oauth_account().unwrap().unwrap()["emailAddress"], "b@home.com");

    // Cancelling a sign-in restores the previous account.
    core.begin_login(Some("x@y.com".into())).unwrap();
    assert!(live::read_credentials().unwrap().is_none());
    core.cancel_login().unwrap();
    assert_eq!(live::read_credentials().unwrap().unwrap(), creds("b1", 2000));
    assert_eq!(live::read_oauth_account().unwrap().unwrap()["emailAddress"], "b@home.com");

    // A login made outside the app shows up as an unsaved account, and
    // switching away saves it rather than losing it.
    live::write_credentials(&creds("c1", 3000)).unwrap();
    live::set_oauth_account(Some(&oauth("acc-c", "c@side.io"))).unwrap();
    assert_eq!(core.ui_state().current.unwrap().email, "c@side.io");
    core.switch_to(&id_a).unwrap();
    assert_eq!(core.store.data.profiles.len(), 3);
    assert_eq!(live::read_credentials().unwrap().unwrap(), creds("a3", 6000));

    // Rename and remove.
    core.rename(&id_b, "  Home   lab ").unwrap();
    assert_eq!(core.store.get(&id_b).unwrap().label, "Home lab");
    core.remove(&id_b).unwrap();
    assert!(core.store.get(&id_b).is_none());
    assert!(core.store.secret_get(&id_b).unwrap().is_none());

    // Profiles persist across restarts.
    let reloaded = Core::new();
    assert_eq!(reloaded.store.data.profiles.len(), 2);
    assert_eq!(reloaded.store.get(&id_a).unwrap().label, "Work");
}
