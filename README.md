<p align="center"><img src="src-tauri/icons/128x128@2x.png" width="128" height="128" alt="Claude Switch icon"></p>

# Claude Switch

A small status bar app for macOS and Linux that switches Claude Code between your Claude accounts (work, personal, and any others) in one click.

Requires [Claude Code](https://docs.claude.com/en/docs/claude-code) signed in with a Claude subscription.

![Claude Switch in light and dark mode](docs/screenshot.png)

- **One click to switch.** Click the menu bar icon and pick an account. The menu bar shows which one is active.
- **Add accounts without logging out.** "Add account…" opens a terminal running `claude auth login`. When you finish, the new account is saved automatically.
- **Tokens stay fresh.** Claude Code rotates its refresh tokens. Claude Switch copies the newest token back to the account it belongs to before every switch, and every 30 seconds while that account is active.
- **Two accounts at once.** Right-click an account and choose **Open Terminal with This Account**. Every `claude` in that window uses it, while everything else stays on the menu bar choice.
- **Accounts by folder.** **Use in Folder…** marks a project folder. With Folder Accounts on (zsh and bash), `claude` in that folder and below uses that account automatically.
- **Notices outside changes.** If you run `/login` inside Claude Code, the app sees the new account and offers to save it.
- **Looks like part of macOS.** The popover follows the Wi-Fi and Bluetooth menus: system colors, your accent color, light and dark mode, native right-click menus and alerts, and no Dock icon. Right-click the menu bar icon for a plain menu. On Linux the whole switcher lives in the tray menu, with a small window for renaming and settings.

## Compared with csw

Inspired by [mtxr/claude-switch](https://github.com/mtxr/claude-switch) (`csw`), a command-line tool for the same job.

| | Claude Switch | csw |
|---|---|---|
| Switch accounts | Menu bar, one click | `csw use <name>` |
| Active account always visible | Yes, in the menu bar | `csw whoami` |
| Add an account | Guided: signs in and saves automatically | `new`, `login`, `save` |
| Saved tokens kept fresh | Background sync every 30s | When a command runs |
| Expiry warnings | Yes | No |
| Two accounts at once | Per terminal window | Per terminal |
| Account by folder | `.claude-account` + zsh/bash hook | `.csw` + zsh/bash/fish hook |
| Settings and history | Shared by all accounts | Separate per account |
| Claude desktop app | No | Yes (macOS) |

Use one or the other, not both: they manage the same Claude Code login.

## How it works

Claude Code keeps its login in two places. A switch replaces both and leaves everything else alone:

| What | macOS | Linux |
|---|---|---|
| OAuth login | Keychain item `Claude Code-credentials` | `~/.claude/.credentials.json` |
| Account details | `oauthAccount` in `~/.claude.json` | same |

Settings, history, projects, MCP servers and plugins are **shared** by every account. Only the identity changes.

Claude Switch keeps its own data here:

| What | macOS | Linux |
|---|---|---|
| Account list (names, emails) | `~/Library/Application Support/claude-switch/profiles.json` | `~/.config/claude-switch/profiles.json` |
| Saved logins | Keychain, service `Claude Switch`, one item per account | `~/.config/claude-switch/credentials/<id>.json`, mode `0600` |

On macOS every Keychain access goes through `/usr/bin/security`, the same tool Claude Code uses, so no "allow access" prompts appear. Secrets are passed to it over stdin as hex, never as command-line arguments. On Linux, saved logins get the same file protection Claude Code gives its own credentials.

### Terminals and folders with their own account

Claude Code keeps a separate login for each config directory named by `CLAUDE_CONFIG_DIR`. For per-terminal and per-folder use, each account gets one at `~/.claude-switch/sessions/<id>/`:

- Every entry of `~/.claude` (settings, `CLAUDE.md`, agents, skills, plugins, history) is a symlink back to the original, so your setup stays shared.
- The login and `.claude.json` are the session's own. `.claude.json` is refreshed from `~/.claude.json` (MCP servers, project settings) whenever the app prepares the directory, keeping projects first trusted inside the session.
- The first time, the account signs in once there (`claude auth login`), creating its own token. The menu bar login and the session never share a refresh token, so neither can invalidate the other.

**Use in Folder…** writes a `.claude-account` file holding the account id. With Folder Accounts on, `~/.claude-switch/hook.sh` is sourced from `~/.zshrc` / `~/.bashrc` (a marked block that Settings removes again). Before each prompt it looks for the nearest `.claude-account` above the current directory and exports `CLAUDE_CONFIG_DIR`. It never overrides a `CLAUDE_CONFIG_DIR` you set yourself.

Removing an account deletes its session directory (symlinks are removed, never followed), its session login and the `.claude-account` files it wrote.

The app makes **no network requests**. It never revokes tokens: when you add an account, the current login is saved first and then only removed from Claude Code's local storage.

## Install

### Build from source

You need [Rust](https://rustup.rs) and Node.js 18+.

```bash
npm install
npm run build
```

The bundles are written to `src-tauri/target/release/bundle/`:

- macOS: `macos/Claude Switch.app` and `dmg/Claude Switch_0.1.0_aarch64.dmg`
- Linux: `deb/`, `rpm/` and `appimage/`

On Linux, install the build dependencies first (Debian/Ubuntu):

```bash
sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev build-essential
```

On GNOME you also need the [AppIndicator extension](https://extensions.gnome.org/extension/615/appindicator-support/) (preinstalled on Ubuntu) for tray icons to show up.

### macOS: first launch

The app is not signed with an Apple Developer ID. The first time you open it, right-click **Claude Switch.app** in Finder and choose **Open**. Alternatively, run:

```bash
xattr -dr com.apple.quarantine "/Applications/Claude Switch.app"
```

## Use

1. Launch the app. If Claude Code is already signed in, that account appears with a **Save** button. Click it, type a name such as "Work", and press Return.
2. Click **Add account…**. A terminal opens with `claude auth login`. Sign in with your other account in the browser. The app saves it and asks you to name it.
3. Click any account to switch. Shortcuts: `⌘1`–`⌘9` (`Ctrl+1`–`Ctrl+9` on Linux).
4. Right-click an account to:
   - **Open Terminal with This Account**: a window where every `claude` uses it, alongside your other terminals.
   - **Use in Folder…**: pick a project folder. New terminal tabs in that folder use this account. The first time, it asks to turn on Folder Accounts and signs the account in once.
   - **Folders**: stop using it in a folder.
   - **Rename…**, **Sign In Again…** (if its saved login expired), **Remove…**

**After switching, restart any Claude Code sessions you have open.** A running session can keep using the account it started with.

**Settings…** has **Launch at Login**, **Show Name in Menu Bar** (Panel on Linux) and **Folder Accounts**.

## Limitations

- The menu bar switch manages the default Claude Code install (`~/.claude`). If you export your own `CLAUDE_CONFIG_DIR`, the app leaves it alone.
- Folder Accounts supports zsh and bash, not fish.
- It switches Claude Code only, not the Claude desktop app.
- It is built for Claude subscription logins (Pro, Max, Team, Enterprise). Console API-key logins are untested.
- Saved logins that sit unused eventually expire, like any refresh token. When one gets close, the app shows the time left. Using the account in Claude Code for a moment renews it. If it has already expired, use **Sign In Again…**.
- Developed and tested on macOS. The Linux build has not been run yet.

## Development

```bash
npm run dev                          # run with hot reload of ui/
cd src-tauri && cargo test           # unit tests + end-to-end test (switching, sessions, folders, shell hook)
npm run icons                        # re-render the icons with Core Graphics (macOS)
```

The end-to-end test runs in a temporary home directory. It covers the full switching cycle (save, add, switch, token refresh, cancel, rename, remove), per-account session directories, folder markers, installing and removing the shell hook, and the hook itself in zsh and bash. Keychain items get a per-run prefix and are deleted afterwards, so your real login is never touched.

Layout:

```
ui/                  popover UI (plain HTML/CSS/JS, no build step)
src-tauri/src/
  main.rs            commands, popover placement, file watcher
  switcher.rs        switching logic and token sync
  live.rs            Claude Code's live login and ~/.claude.json
  store.rs           saved accounts and their logins
  sessions.rs        per-account config dirs and .claude-account folder markers
  shell.rs           zsh/bash hook for folder accounts
  keychain.rs        macOS Keychain via /usr/bin/security
  tray.rs            status bar icon and menu
  terminal.rs        terminal windows: sign-in, and one account per window
scripts/
  make-icons.swift   renders the app and tray icons
```
