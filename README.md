<p align="center"><img src="src-tauri/icons/128x128@2x.png" width="128" height="128" alt="Claude Switch icon"></p>

# Claude Switch

A small status bar app for macOS and Linux that switches Claude Code between your Claude accounts (work, personal, and any others) in one click.

Requires [Claude Code](https://docs.claude.com/en/docs/claude-code) signed in with a Claude subscription.

![Claude Switch in light and dark mode](docs/screenshot.png)

- **One click to switch.** Click the menu bar icon and pick an account. The menu bar shows which one is active.
- **Add accounts without logging out.** "Add account…" opens a terminal running `claude auth login`. When you finish, the new account is saved automatically.
- **Tokens stay fresh.** Claude Code rotates its refresh tokens. Claude Switch copies the newest token back to the account it belongs to before every switch, and every 30 seconds while that account is active.
- **Two accounts at once.** Right-click an account and choose **Open Terminal with This Account**. Every `claude` in that window uses it, while everything else stays on the menu bar choice.
- **Accounts by folder.** Put a `.claude-account` file with an account's name in any folder (or use **Use in Folder…**). With Folder Accounts on (zsh and bash), `claude` in that folder and every folder below it uses that account automatically.
- **Menu bar follows your terminal.** When a terminal is in front, the menu bar shows the account Claude Code would use in that tab (folder or window), and goes back to the menu bar account when you leave the terminal.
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
- It is signed in with the account's saved login, so a folder or window needs no second sign-in. Claude Code refreshes logins from time to time; the app copies the newest one between the saved copy, the session and (if that account is active) the menu bar login every 30 seconds and before each switch, so no copy goes stale. If you use the same account in the menu bar and a folder at the same moment, a refresh can still occasionally make one of them ask you to sign in again.
- A session you signed in to a different account by hand is left alone.

With Folder Accounts on, `~/.claude-switch/hook.sh` is sourced from `~/.zshrc` / `~/.bashrc` (a marked block that Settings removes again). Before each prompt it looks for the nearest `.claude-account` in the current folder or any parent and exports `CLAUDE_CONFIG_DIR` for that account. It prints one line when the account changes, warns about names it doesn't know, and never overrides a `CLAUDE_CONFIG_DIR` you set yourself.

A `.claude-account` file holds an account's **name, email or id** on its first non-comment line, in any letter case. The app keeps `~/.claude-switch/accounts` (names and emails) current for the hook. A marker in a parent folder covers everything below it, and a nearer one wins:

```bash
echo work > ~/code/acme/.claude-account                   # all of ~/code/acme uses "Work"
echo me@gmail.com > ~/code/acme/oss/.claude-account      # except this subtree
```

**Use in Folder…** writes the same file for you (with the account id, so renaming the account doesn't break it) and lists the folder under the account's **Folders** menu.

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
   - **Open Terminal with This Account**: a window in your chosen terminal, starting in your Start Folder (or one of the account's folders), where every `claude` uses it, alongside your other terminals.
   - **Use in Folder…**: pick a project folder. New terminal tabs in that folder, and every folder below it, use this account. The first time, it asks to turn on Folder Accounts. You can also write the `.claude-account` file yourself (see above).
   - **Folders**: stop using it in a folder.
   - **Rename…**, **Sign In Again…** (if its saved login expired), **Remove…**

**After switching, restart any Claude Code sessions you have open.** A running session can keep using the account it started with.

**Settings…** has:

- **Launch at Login**
- **Show Name in Menu Bar** (Panel on Linux)
- **Show Terminal's Account**: the menu bar shows the account of the terminal tab in front (macOS: Ghostty, iTerm, Terminal). macOS asks once to let Claude Switch query the terminal.
- **Terminal**: the app for windows Claude Switch opens: Ghostty, iTerm or Terminal on macOS (whichever are installed), or your installed terminals on Linux. **System Default** uses whatever opens `.command` files.
- **Start Folder**: where **Open Terminal with This Account** starts. When an account has folders, that item becomes a submenu so you can open straight into one of them.
- **Folder Accounts**

## Limitations

- The menu bar switch manages the default Claude Code install (`~/.claude`). If you export your own `CLAUDE_CONFIG_DIR`, the app leaves it alone.
- Folder Accounts supports zsh and bash, not fish.
- Showing the terminal's account works with Ghostty, iTerm and Terminal on macOS. For a shell sitting at its prompt it relies on the Folder Accounts hook or on windows opened by the app; an account you `export CLAUDE_CONFIG_DIR=…` by hand is only seen once a program runs.
- It switches Claude Code only, not the Claude desktop app.
- It is built for Claude subscription logins (Pro, Max, Team, Enterprise). Console API-key logins are untested.
- Saved logins that sit unused eventually expire, like any refresh token. When one gets close, the app shows the time left. Using the account in Claude Code for a moment renews it. If it has already expired, use **Sign In Again…**.
- Developed and tested on macOS. The Linux build has not been run yet.

## Troubleshooting

- **Menu bar doesn't follow the terminal:** the app needs permission to query your terminal. Allow it when macOS asks, or turn on your terminal under **Claude Switch** in System Settings → Privacy & Security → Automation (Settings… links there). Tabs opened before Folder Accounts was turned on need to be reopened.
- **What does the app see?** `~/.claude-switch/status.json` shows the app in front, the focused tab, which account it uses and the menu bar title.
- **Which account is this folder using?** Run `claude auth status` there.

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
  sessions.rs        per-account config dirs, their logins and .claude-account markers
  focus.rs           which account the focused terminal tab uses (macOS)
  shell.rs           zsh/bash hook for folder accounts
  keychain.rs        macOS Keychain via /usr/bin/security
  tray.rs            status bar icon and menu
  terminal.rs        terminal windows: sign-in, and one account per window
scripts/
  make-icons.swift   renders the app and tray icons
```
