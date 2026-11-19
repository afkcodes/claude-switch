//! Which account Claude Code would use in the terminal tab you are looking at.
//!
//! When a supported terminal is frontmost, its focused tab is asked for its
//! tty (and, in Ghostty, its foreground process) through AppleScript, run in
//! process on the main thread. The answer comes from that process:
//!
//! - a running program (such as `claude`) carries the CLAUDE_CONFIG_DIR it
//!   was started with;
//! - an idle shell carries the one its window was opened with ("Open Terminal
//!   with This Account"), otherwise the folder it is in decides, through the
//!   same `.claude-account` lookup the shell hook does.
//!
//! macOS only. Elsewhere `current` always returns `None`.

use crate::store::Profile;

/// What the focused terminal tab uses.
#[derive(Clone, Debug, PartialEq)]
pub enum Focus {
    /// The menu bar account (no CLAUDE_CONFIG_DIR).
    Default,
    /// A saved account's own session dir.
    Account(String),
    /// Some other CLAUDE_CONFIG_DIR the user set.
    Other,
}

/// Result of one look at the screen.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum Seen {
    /// A terminal is in front; this is what its focused tab uses.
    Terminal(Focus),
    /// Claude Switch itself is in front (its popover is open): keep the last answer.
    Ourselves,
    /// Something else is in front.
    Elsewhere,
    /// A terminal is in front but would not answer (scripting turned off,
    /// no window).
    Refused,
    /// The user said no to letting Claude Switch query this terminal.
    NotAllowed,
}

#[cfg(target_os = "macos")]
pub use mac::{current, last_tab};

#[cfg(not(target_os = "macos"))]
pub fn current(_app: &tauri::AppHandle, _profiles: &[Profile], _hook: bool) -> Seen {
    Seen::Elsewhere
}

/// Maps a CLAUDE_CONFIG_DIR value to a saved account.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn from_config_dir(dir: &str, profiles: &[Profile]) -> Focus {
    let root = crate::paths::switch_home().join("sessions");
    let path = std::path::Path::new(dir.trim_end_matches('/'));
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if parent == root => {
            let id = name.to_string_lossy();
            if profiles.iter().any(|p| p.id == id) {
                Focus::Account(id.to_string())
            } else {
                Focus::Other
            }
        }
        _ => Focus::Other,
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{from_config_dir, Focus, Seen};
    use crate::store::Profile;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{msg_send, AllocAnyThread};
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSAppleEventDescriptor, NSAppleScript, NSString};
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;
    use tauri::AppHandle;

    /// The terminal's raw answer last time, for the status file.
    static LAST_REPLY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

    /// What the focused tab reported last time, for the status file.
    static LAST_TAB: std::sync::Mutex<Option<(i32, String, String, i32)>> = std::sync::Mutex::new(None);

    /// The focused tab as last seen: reported pid, tty, process name, and the
    /// process actually used.
    pub fn last_tab() -> Option<serde_json::Value> {
        let reply = LAST_REPLY.lock().ok().and_then(|r| r.clone());
        let last = LAST_TAB.lock().ok().and_then(|l| l.clone());
        if reply.is_none() && last.is_none() {
            return None;
        }
        Some(serde_json::json!({
            "reply": reply,
            "reportedPid": last.as_ref().map(|l| l.0),
            "tty": last.as_ref().map(|l| l.1.clone()),
            "process": last.as_ref().map(|l| l.2.clone()),
            "usedPid": last.as_ref().map(|l| l.3),
        }))
    }

    /// (bundle id, AppleScript returning "<foreground pid or 0>\t<tty>").
    const TERMINALS: &[(&str, &str)] = &[
        (
            "com.mitchellh.ghostty",
            r#"with timeout of 1 second
tell application id "com.mitchellh.ghostty"
set t to focused terminal of selected tab of front window
return ((pid of t) as text) & (character id 9) & (tty of t)
end tell
end timeout"#,
        ),
        (
            "com.googlecode.iterm2",
            r#"with timeout of 1 second
tell application id "com.googlecode.iterm2" to return "0" & (character id 9) & (tty of current session of current window)
end timeout"#,
        ),
        (
            "com.apple.Terminal",
            r#"with timeout of 1 second
tell application id "com.apple.Terminal" to return "0" & (character id 9) & (tty of selected tab of front window)
end timeout"#,
        ),
    ];

    /// Runs `f` on the main thread (AppKit and NSAppleScript live there) and
    /// waits for its answer. A panic inside never reaches AppKit.
    fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        app.run_on_main_thread(move || {
            if let Ok(v) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
                let _ = tx.send(v);
            }
        })
        .ok()?;
        rx.recv_timeout(Duration::from_secs(5)).ok()
    }

    pub fn current(app: &AppHandle, profiles: &[Profile], hook: bool) -> Seen {
        let own = app.config().identifier.clone();
        let front = on_main(app, || {
            NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .and_then(|a| a.bundleIdentifier())
                .map(|b| b.to_string())
        })
        .flatten();
        let Some(front) = front else { return Seen::Elsewhere };
        if front == own {
            return Seen::Ourselves;
        }
        let Some((bundle, script)) = TERMINALS.iter().find(|(id, _)| *id == front) else {
            return Seen::Elsewhere;
        };

        // Ask for Automation permission the proper way first: this keeps the
        // macOS prompt up until the user answers (an AppleEvent that times out
        // would withdraw it). Blocks this background thread while asking.
        match permission(bundle, false) {
            Permission::Granted => {}
            Permission::NeedsConsent => match permission(bundle, true) {
                Permission::Granted => {}
                Permission::Denied => return Seen::NotAllowed,
                _ => return Seen::Refused,
            },
            Permission::Denied => return Seen::NotAllowed,
            Permission::Other => return Seen::Refused,
        }

        let script = script.to_string();
        let reply = on_main(app, move || run_applescript(&script)).flatten();
        if let Ok(mut last) = LAST_REPLY.lock() {
            *last = reply.clone();
        }
        match reply {
            Some(reply) => match parse_reply(&reply) {
                Some((pid, tty)) => Seen::Terminal(classify(pid, &tty, profiles, hook)),
                None => Seen::Terminal(Focus::Default),
            },
            // Scripting turned off in the terminal, or no window: cannot tell.
            None => Seen::Refused,
        }
    }

    #[derive(PartialEq, Debug)]
    pub enum Permission {
        Granted,
        NeedsConsent,
        Denied,
        Other,
    }

    #[repr(C)]
    struct AEDesc {
        descriptor_type: u32,
        data_handle: *mut c_void,
    }

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn AECreateDesc(type_code: u32, data: *const c_void, size: isize, result: *mut AEDesc) -> i16;
        fn AEDisposeDesc(desc: *mut AEDesc) -> i16;
        fn AEDeterminePermissionToAutomateTarget(target: *const AEDesc, class: u32, id: u32, ask: u8) -> i32;
    }

    const fn four_cc(c: &[u8; 4]) -> u32 {
        (c[0] as u32) << 24 | (c[1] as u32) << 16 | (c[2] as u32) << 8 | c[3] as u32
    }

    /// Whether Claude Switch may send Apple Events to `bundle`. With `ask`,
    /// shows the macOS consent prompt (if undecided) and waits for the answer.
    pub fn permission(bundle: &str, ask: bool) -> Permission {
        let mut target = AEDesc { descriptor_type: 0, data_handle: std::ptr::null_mut() };
        let id = bundle.as_bytes();
        let err = unsafe { AECreateDesc(four_cc(b"bund"), id.as_ptr() as *const c_void, id.len() as isize, &mut target) };
        if err != 0 {
            return Permission::Other;
        }
        let any = four_cc(b"****");
        let status = unsafe { AEDeterminePermissionToAutomateTarget(&target, any, any, ask as u8) };
        unsafe { AEDisposeDesc(&mut target) };
        match status {
            0 => Permission::Granted,
            -1744 => Permission::NeedsConsent, // errAEEventWouldRequireUserConsent
            -1743 => Permission::Denied,       // errAEEventNotPermitted
            _ => Permission::Other,            // e.g. procNotFound
        }
    }

    /// Runs a script and returns its text result, or None on any error
    /// (including "not allowed to control this app").
    fn run_applescript(source: &str) -> Option<String> {
        let source = NSString::from_str(source);
        let script = NSAppleScript::initWithSource(NSAppleScript::alloc(), &source)?;
        // -executeAndReturnError: returns nil on failure, which the generated
        // binding treats as impossible (and panics on), so call it directly.
        let no_error_info: *mut *mut AnyObject = std::ptr::null_mut();
        let result: Option<Retained<NSAppleEventDescriptor>> =
            unsafe { msg_send![&*script, executeAndReturnError: no_error_info] };
        result?.stringValue().map(|s| s.to_string())
    }

    fn parse_reply(reply: &str) -> Option<(i32, String)> {
        let (pid, tty) = reply.split_once('\t')?;
        let tty = tty.trim().trim_start_matches("/dev/").to_string();
        let pid = pid.trim().parse::<i32>().unwrap_or(0);
        if pid <= 0 && tty.is_empty() {
            return None;
        }
        Some((pid, tty))
    }

    /// The foreground process of a tty, preferring `claude` in a pipeline.
    fn foreground_of_tty(tty: &str) -> Option<i32> {
        let out = Command::new("/bin/ps")
            .args(["-t", tty, "-o", "pid=,stat=,comm="])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let fg: Vec<(i32, String)> = text
            .lines()
            .filter_map(|l| {
                let mut parts = l.split_whitespace();
                let pid = parts.next()?.parse().ok()?;
                let stat = parts.next()?;
                let comm = parts.collect::<Vec<_>>().join(" ");
                stat.contains('+').then_some((pid, comm))
            })
            .collect();
        fg.iter()
            .find(|(_, c)| c.rsplit('/').next() == Some("claude"))
            .or_else(|| fg.first())
            .map(|(pid, _)| *pid)
    }

    fn classify(reported: i32, tty: &str, profiles: &[Profile], hook: bool) -> Focus {
        // Terminals may report the `login` wrapper rather than what runs in
        // the tab; then look up the tab's foreground process ourselves.
        let mut pid = reported;
        if pid > 0 && proc_name(pid).as_deref() == Some("login") {
            pid = 0;
        }
        if pid <= 0 {
            pid = foreground_of_tty(tty).unwrap_or(0);
        }
        let name = if pid > 0 { proc_name(pid).unwrap_or_default() } else { String::new() };
        if let Ok(mut last) = LAST_TAB.lock() {
            *last = Some((reported, tty.to_string(), name.clone(), pid));
        }
        if pid <= 0 {
            return Focus::Default;
        }
        let shell = matches!(
            name.trim_start_matches('-'),
            "zsh" | "bash" | "sh" | "fish" | "dash" | "ksh" | "tcsh" | "nu"
        );
        // A program's environment is what it was started with, which already
        // includes anything the shell hook exported; a shell's is its own
        // starting environment.
        if !shell {
            if let Some(dir) = proc_env_var(pid, "CLAUDE_CONFIG_DIR") {
                return if dir.is_empty() { Focus::Default } else { from_config_dir(&dir, profiles) };
            }
        }
        // A login shell's environment is not readable; the hook and account
        // windows leave a note per tty, tied to the shell's pid.
        let shell_pid = if shell { Some(pid) } else { shell_of_tty(tty) };
        if let Some(dir) = tty_note(tty, shell_pid.unwrap_or(0)) {
            return if dir.is_empty() { Focus::Default } else { from_config_dir(&dir, profiles) };
        }
        if shell && hook {
            if let Some(cwd) = proc_cwd(pid) {
                if let Some(id) = crate::sessions::resolve_marker(&cwd, profiles) {
                    return Focus::Account(id);
                }
            }
        }
        Focus::Default
    }

    /// The note a shell left for this tty, if that shell is the one given or
    /// is still alive on this tty (so notes from closed tabs are ignored).
    fn tty_note(tty: &str, pid: i32) -> Option<String> {
        if tty.is_empty() {
            return None;
        }
        let text = std::fs::read_to_string(crate::paths::switch_home().join("tty").join(tty)).ok()?;
        let (who, dir) = text.trim_end_matches('\n').split_once('\t')?;
        let who: i32 = who.trim().parse().ok()?;
        (who == pid || on_tty(who, tty)).then(|| dir.to_string())
    }

    /// Whether process `pid` is alive and attached to `tty`.
    fn on_tty(pid: i32, tty: &str) -> bool {
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = std::fs::metadata(format!("/dev/{tty}")) else { return false };
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as c_int;
        let n = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut c_void, size) };
        n == size && info.e_tdev as u64 == meta.rdev() as u64
    }

    /// The interactive shell on a tty (the one a note would name).
    fn shell_of_tty(tty: &str) -> Option<i32> {
        if tty.is_empty() {
            return None;
        }
        let out = Command::new("/bin/ps").args(["-t", tty, "-o", "pid=,comm="]).output().ok()?;
        String::from_utf8_lossy(&out.stdout).lines().rev().find_map(|l| {
            let (pid, comm) = l.trim().split_once(char::is_whitespace)?;
            let name = comm.trim().rsplit('/').next()?.trim_start_matches('-');
            matches!(name, "zsh" | "bash" | "sh" | "fish").then(|| pid.parse().ok()).flatten()
        })
    }

    fn proc_name(pid: i32) -> Option<String> {
        let mut buf = [0u8; 256];
        let n = unsafe { libc::proc_name(pid, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
        (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).to_string())
    }

    fn proc_cwd(pid: i32) -> Option<PathBuf> {
        let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as c_int;
        let n = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, &mut info as *mut _ as *mut c_void, size)
        };
        if n != size {
            return None;
        }
        let raw = info.pvi_cdir.vip_path.as_ptr() as *const c_char;
        let path = unsafe { CStr::from_ptr(raw) }.to_string_lossy().to_string();
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    /// Reads one variable from a process's starting environment
    /// (KERN_PROCARGS2: argc, exec path, padding, argv, then environ).
    fn proc_env_var(pid: i32, key: &str) -> Option<String> {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut size: libc::size_t = 0;
        let r = unsafe {
            libc::sysctl(mib.as_mut_ptr(), 3, std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0)
        };
        if r != 0 || size < 4 {
            return None;
        }
        let mut buf = vec![0u8; size];
        let r = unsafe {
            libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr() as *mut c_void, &mut size, std::ptr::null_mut(), 0)
        };
        if r != 0 {
            return None;
        }
        buf.truncate(size);
        let argc = i32::from_ne_bytes(buf[..4].try_into().ok()?) as usize;
        let mut rest = &buf[4..];
        // exec path, then NUL padding
        let end = rest.iter().position(|&b| b == 0)?;
        rest = &rest[end..];
        let start = rest.iter().position(|&b| b != 0)?;
        rest = &rest[start..];
        let mut strings = rest.split(|&b| b == 0);
        for _ in 0..argc {
            strings.next()?;
        }
        let prefix = format!("{key}=");
        for s in strings {
            if s.is_empty() {
                break;
            }
            if let Some(v) = s.strip_prefix(prefix.as_bytes()) {
                return Some(String::from_utf8_lossy(v).to_string());
            }
        }
        None
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn reads_process_details() {
            // Note: macOS hides the environment of sandboxed processes, so the
            // environment check only runs where it is readable.
            let child = Command::new("/bin/sleep")
                .arg("5")
                .env("CLAUDE_CONFIG_DIR", "/tmp/probe-dir")
                .current_dir("/tmp")
                .spawn()
                .unwrap();
            let pid = child.id() as i32;
            std::thread::sleep(Duration::from_millis(100));
            if let Some(v) = proc_env_var(pid, "CLAUDE_CONFIG_DIR") {
                assert_eq!(v, "/tmp/probe-dir");
            }
            assert_eq!(proc_env_var(pid, "NOT_SET_ANYWHERE_XYZ"), None);
            let cwd = proc_cwd(pid).unwrap();
            assert!(cwd.ends_with("tmp"), "{cwd:?}");
            assert_eq!(proc_name(pid).as_deref(), Some("sleep"));
            let mut child = child;
            let _ = child.kill();
            let _ = child.wait();
        }

        #[test]
        fn failing_script_does_not_panic() {
            assert_eq!(run_applescript("error \"boom\""), None);
            assert_eq!(run_applescript("return \"ok\"").as_deref(), Some("ok"));
        }

        #[test]
        fn parses_terminal_replies() {
            assert_eq!(parse_reply("123\t/dev/ttys004"), Some((123, "ttys004".into())));
            assert_eq!(parse_reply("0\t/dev/ttys001"), Some((0, "ttys001".into())));
            assert_eq!(parse_reply("garbage"), None);
        }
    }
}
