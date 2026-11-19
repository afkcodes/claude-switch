//! End-to-end switching scenario against a throwaway HOME and throwaway
//! Keychain entries (service names get a per-run prefix), so the real
//! Claude Code login is never read or written.

use crate::live;
use crate::switcher::Core;
use crate::{sessions, shell};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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
        // Per-account session logins (their service names are hashed paths).
        #[cfg(target_os = "macos")]
        if let Ok(entries) = fs::read_dir(self.home.join(".claude-switch/sessions")) {
            for e in entries.flatten() {
                let service = crate::keychain::svc(&sessions::keychain_service(&e.path()));
                let _ = crate::keychain::delete(&service, None);
            }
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

    sessions_and_folders(&home, &id_a);
}

fn is_link_to(link: &Path, target: &Path) -> bool {
    fs::read_link(link).map(|t| t == target).unwrap_or(false)
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// "Open Terminal with This Account" and "Use in Folder" plumbing.
fn sessions_and_folders(home: &Path, id_a: &str) {
    let main = home.join(".claude");
    fs::create_dir_all(main.join("skills")).unwrap();
    fs::write(main.join("settings.json"), "{\"theme\":\"dark\"}").unwrap();
    let mut core = Core::new();

    // The account's own dir mirrors ~/.claude, keeps its config private, and
    // is signed in with the account's saved (menu bar) login: no second sign-in.
    let (_, dir, needs_login) = core.open_session(id_a).unwrap();
    assert!(!needs_login, "reuses the saved login");
    assert_eq!(dir, home.join(".claude-switch/sessions").join(id_a));
    assert!(is_link_to(&dir.join("settings.json"), &main.join("settings.json")));
    assert!(is_link_to(&dir.join("skills"), &main.join("skills")));
    assert!(!is_link_to(&dir.join(".credentials.json"), &main.join(".credentials.json")));
    let saved = core.store.secret_get(id_a).unwrap().unwrap();
    assert_eq!(sessions::read_login(&dir).unwrap().as_deref(), Some(saved.as_str()));
    let cfg = read_json(&dir.join(".claude.json"));
    assert_eq!(cfg["numStartups"], 3, "main config is mirrored");
    assert_eq!(cfg["oauthAccount"]["emailAddress"], "a@work.com");

    // Claude Code refreshes the login inside the folder session: the newer
    // token reaches the saved copy and (A is the menu bar account) the menu
    // bar login, so neither copy goes stale.
    sessions::write_login(&dir, &creds("sess", 9000)).unwrap();
    core.sync_all();
    assert_eq!(core.store.secret_get(id_a).unwrap().unwrap(), creds("sess", 9000));
    assert_eq!(live::read_credentials().unwrap().unwrap(), creds("sess", 9000));

    // The other way round: the menu bar login refreshes, and after the
    // debounce tick the folder session gets it.
    live::write_credentials(&creds("main", 9500)).unwrap();
    core.sync_all();
    assert_eq!(sessions::read_login(&dir).unwrap().unwrap(), creds("sess", 9000), "debounced");
    core.sync_all();
    assert_eq!(core.store.secret_get(id_a).unwrap().unwrap(), creds("main", 9500));
    assert_eq!(sessions::read_login(&dir).unwrap().unwrap(), creds("main", 9500));

    // A project trusted only inside the session survives a refresh.
    let mut own = read_json(&dir.join(".claude.json"));
    own["projects"]["/only-in-session"] = json!({"hasTrustDialogAccepted": true});
    fs::write(dir.join(".claude.json"), own.to_string()).unwrap();
    let (_, _, needs_login) = core.open_session(id_a).unwrap();
    assert!(!needs_login);
    let cfg = read_json(&dir.join(".claude.json"));
    assert_eq!(cfg["oauthAccount"]["emailAddress"], "a@work.com");
    assert_eq!(cfg["projects"]["/only-in-session"]["hasTrustDialogAccepted"], true);
    assert!(cfg["projects"]["/x"].is_object(), "main projects are kept too");

    // Mark a folder.
    let project = home.join("code/api");
    fs::create_dir_all(project.join("src")).unwrap();
    let project = project.canonicalize().unwrap();
    core.bind_folder(id_a, &project).unwrap();
    assert_eq!(sessions::bound_id(&project).as_deref(), Some(id_a));
    assert_eq!(core.folders_of(id_a), vec![project.to_string_lossy().to_string()]);
    assert_eq!(core.ui_state().profiles.iter().find(|p| p.id == id_a).unwrap().folders, 1);

    // Shell integration: install keeps the user's rc content, and the hook
    // picks the account below the marked folder in zsh and bash.
    fs::write(home.join(".zshrc"), "export FOO=1\n").unwrap();
    fs::write(home.join(".bashrc"), "alias ll='ls -l'\n").unwrap();
    shell::install().unwrap();
    assert!(shell::is_installed());
    assert!(fs::read_to_string(home.join(".zshrc")).unwrap().starts_with("export FOO=1\n"));
    let script = format!(
        ". '{hook}'; cd '{sub}'; _claude_switch_hook; printf '%s\\n' \"${{CLAUDE_CONFIG_DIR-}}\"; \
         cd /; _claude_switch_hook; printf '[%s]\\n' \"${{CLAUDE_CONFIG_DIR-}}\"; \
         export CLAUDE_CONFIG_DIR=/mine; cd '{sub}'; _claude_switch_hook; printf '%s\\n' \"$CLAUDE_CONFIG_DIR\"",
        hook = shell::hook_file().display(),
        sub = project.join("src").display()
    );
    for sh in ["zsh", "bash"] {
        if crate::util::find_in_path(sh).is_none() {
            continue;
        }
        let out = Command::new(sh)
            .env("HOME", home)
            .env_remove("CLAUDE_CONFIG_DIR")
            .args(["-c", &script])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines, vec![dir.to_str().unwrap(), "[]", "/mine"], "{sh}: {text}{}", String::from_utf8_lossy(&out.stderr));
    }
    // Hand-written markers: a name (any case) in a parent folder covers every
    // folder below it; a nearer marker (here an email) wins; unknown names warn.
    let other = core.store.data.profiles.iter().find(|p| p.id != id_a).unwrap().clone();
    let other_dir = home.join(".claude-switch/sessions").join(&other.id);
    assert!(other_dir.is_dir(), "every saved account has a session dir ready");
    let tree = home.join("code/team").canonicalize().unwrap_or_else(|_| {
        fs::create_dir_all(home.join("code/team")).unwrap();
        home.join("code/team").canonicalize().unwrap()
    });
    fs::create_dir_all(tree.join("a/b/c")).unwrap();
    fs::create_dir_all(tree.join("side/x")).unwrap();
    fs::create_dir_all(home.join("code/typo/x")).unwrap();
    fs::write(tree.join(sessions::MARKER), "# my team repos\n  WORK  \n").unwrap();
    fs::write(tree.join("side").join(sessions::MARKER), format!("{}\n", other.email.to_uppercase())).unwrap();
    fs::write(home.join("code/typo").join(sessions::MARKER), "nobody\n").unwrap();
    let script = format!(
        ". '{hook}'; \
         cd '{tree}/a/b/c'; _claude_switch_hook; printf '%s\\n' \"${{CLAUDE_CONFIG_DIR-}}\"; \
         cd '{tree}/side/x'; _claude_switch_hook; printf '%s\\n' \"${{CLAUDE_CONFIG_DIR-}}\"; \
         cd '{tree}'; _claude_switch_hook; printf '%s\\n' \"${{CLAUDE_CONFIG_DIR-}}\"; \
         cd '{home}'; _claude_switch_hook; printf '[%s]\\n' \"${{CLAUDE_CONFIG_DIR-}}\"; \
         cd '{home}/code/typo/x'; _claude_switch_hook; _claude_switch_hook; printf '[%s]\\n' \"${{CLAUDE_CONFIG_DIR-}}\"",
        hook = shell::hook_file().display(),
        tree = tree.display(),
        home = home.display(),
    );
    for sh in ["zsh", "bash"] {
        if crate::util::find_in_path(sh).is_none() {
            continue;
        }
        let out = Command::new(sh)
            .env("HOME", home)
            .env_remove("CLAUDE_CONFIG_DIR")
            .args(["-c", &script])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(
            lines,
            vec![dir.to_str().unwrap(), other_dir.to_str().unwrap(), dir.to_str().unwrap(), "[]", "[]"],
            "{sh}: {stdout}{stderr}"
        );
        assert!(stderr.contains("Claude Code uses Work here"), "{sh}: {stderr}");
        assert_eq!(stderr.matches("no account named \"nobody\"").count(), 1, "{sh} warns once: {stderr}");
    }
    let map = fs::read_to_string(home.join(".claude-switch/accounts")).unwrap();
    assert!(map.contains(&format!("{id_a}\twork\ta@work.com\tWork")), "{map}");

    shell::uninstall().unwrap();
    assert!(!shell::is_installed());
    assert_eq!(fs::read_to_string(home.join(".zshrc")).unwrap(), "export FOO=1\n");
    assert_eq!(fs::read_to_string(home.join(".bashrc")).unwrap(), "alias ll='ls -l'\n");
    assert!(!shell::hook_file().exists());

    // A session signed in to a different account by hand is left alone.
    let mut own = read_json(&dir.join(".claude.json"));
    own["oauthAccount"] = json!({"accountUuid": "someone-else", "emailAddress": "x@y.z"});
    fs::write(dir.join(".claude.json"), own.to_string()).unwrap();
    sessions::write_login(&dir, &creds("other-account", 99_000)).unwrap();
    core.sync_all();
    assert_eq!(core.store.secret_get(id_a).unwrap().unwrap(), creds("main", 9500));

    // Unmark, mark again, then removing the account cleans up everything it
    // created, and nothing in the real ~/.claude.
    core.unbind_folder(id_a, &project.to_string_lossy()).unwrap();
    assert!(!project.join(sessions::MARKER).exists());
    core.bind_folder(id_a, &project).unwrap();
    core.remove(id_a).unwrap();
    assert!(!project.join(sessions::MARKER).exists());
    assert!(!dir.exists());
    #[cfg(target_os = "macos")]
    assert!(!crate::keychain::exists(&crate::keychain::svc(&sessions::keychain_service(&dir))));
    assert_eq!(fs::read_to_string(main.join("settings.json")).unwrap(), "{\"theme\":\"dark\"}");
    assert!(main.join("skills").is_dir());
}
