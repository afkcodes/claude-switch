"use strict";

const T = window.__TAURI__;
const invoke = T.core.invoke;
const appWindow = T.window.getCurrentWindow();
const isMac = navigator.userAgent.includes("Mac");
const MOD = isMac ? "⌘" : "Ctrl+";
const WIDTH = isMac ? 300 : 320;
document.documentElement.dataset.platform = isMac ? "macos" : "linux";

// ------------------------------------------------------------------ icons

const icon = {
  chevron:
    '<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M10 3.5 5.5 8l4.5 4.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>',
  person:
    '<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true" fill="currentColor"><circle cx="8" cy="5" r="3"/><path d="M2.5 14c0-3 2.5-4.8 5.5-4.8s5.5 1.8 5.5 4.8z"/></svg>',
  alert:
    '<svg width="12" height="12" viewBox="0 0 16 16" aria-hidden="true" fill="currentColor"><path d="M8 1.2c.4 0 .8.2 1 .6l6 10.6c.4.8-.1 1.7-1 1.7H2c-.9 0-1.4-.9-1-1.7l6-10.6c.2-.4.6-.6 1-.6zm0 9.6a.9.9 0 1 0 0 1.8.9.9 0 0 0 0-1.8zm0-5.6c-.5 0-.8.4-.8.9l.2 3.3c0 .3.3.5.6.5s.6-.2.6-.5l.2-3.3c0-.5-.3-.9-.8-.9z"/></svg>',
  // AppKit-style spoked spinner; CSS steps it round.
  spinner: (() => {
    let spokes = "";
    for (let i = 0; i < 8; i++) {
      spokes += `<line x1="8" y1="1.8" x2="8" y2="4.6" transform="rotate(${i * 45} 8 8)" opacity="${(0.25 + (0.75 * i) / 7).toFixed(2)}"/>`;
    }
    return `<svg class="spin" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" stroke="currentColor" stroke-width="1.6" stroke-linecap="round">${spokes}</svg>`;
  })(),
};

// ------------------------------------------------------------------ state

/** UiState from Rust (see switcher.rs). */
let S = null;
const ui = {
  view: "main", // "main" | "settings"
  renaming: null, // id of the account being renamed
  renameValue: "",
  naming: false, // naming the signed-in, unsaved account
  nameValue: "",
  busy: null, // id being switched to
  error: null,
  hint: null,
  stay: false, // keep the current view when a native dialog hides the popover
};

const esc = (s) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const byId = (id) => S?.profiles.find((p) => p.id === id);

async function load() {
  try {
    S = await invoke("get_state");
  } catch (e) {
    ui.error = String(e);
  }
  // A freshly added account opens in rename mode.
  if (S?.highlight && ui.renaming !== S.highlight && byId(S.highlight)) {
    ui.renaming = S.highlight;
    ui.renameValue = byId(S.highlight).label;
    ui.view = "main";
  }
  if (!S?.current) ui.naming = false;
  render();
}

/** Runs a command that returns UiState; errors show inline. */
async function call(cmd, args = {}) {
  ui.error = null;
  try {
    const next = await invoke(cmd, args);
    if (next) S = next;
    return true;
  } catch (e) {
    ui.error = String(e);
    try {
      S = await invoke("get_state");
    } catch (_) {}
    return false;
  } finally {
    render();
  }
}

// ----------------------------------------------------------------- render

/** True while the DOM is replaced; removing a focused field can fire blur. */
let rendering = false;

function render() {
  if (!S) return;
  const root = document.getElementById("app");
  const focused = document.activeElement?.id;
  rendering = true;
  root.innerHTML = ui.view === "settings" ? settingsView() : mainView();
  rendering = false;

  const field = document.getElementById("rename") || document.getElementById("name");
  if (field) {
    field.focus();
    if (focused !== field.id) field.select();
  } else if (focused) {
    document.getElementById(focused)?.focus();
  }
  fit();
}

function mainView() {
  const err = ui.error || S.error;
  const list = [
    S.pendingLogin ? pendingRow() : "",
    S.current && !S.pendingLogin ? currentRow() : "",
    ...S.profiles.map(accountRow),
  ].join("");

  return `
    <div class="title-row">Claude Code</div>
    <div class="sep"></div>
    ${err ? `<div class="note error">${icon.alert}<span>${esc(err)}</span></div>` : ""}
    <div class="section">Accounts</div>
    ${list || `<div class="note">No saved accounts. Add one to get started.</div>`}
    ${ui.hint ? `<div class="note">${esc(ui.hint)}</div>` : ""}
    <div class="sep"></div>
    ${
      S.pendingLogin
        ? `<button class="item mi" data-act="reopen">Show Sign-in Terminal</button>`
        : `<button class="item mi" data-act="add">Add Account…</button>`
    }
    <button class="item mi" data-act="settings">Settings…</button>
    <div class="sep"></div>
    <button class="item mi" data-act="quit">Quit Claude Switch<span class="key">${MOD}Q</span></button>
  `;
}

function statusLine(p) {
  if (p.expired) return `<span class="bad">Sign-in expired</span> · ${esc(p.email)}`;
  if (p.expiresInDays != null && p.expiresInDays < 3) {
    const when = p.expiresInDays <= 0 ? "today" : p.expiresInDays === 1 ? "tomorrow" : `in ${p.expiresInDays} days`;
    return `<span class="warn">Sign-in expires ${when}</span> · ${esc(p.email)}`;
  }
  const folders = p.folders ? `${p.folders} folder${p.folders === 1 ? "" : "s"}` : "";
  const here = S.terminalAccount === p.id ? `<span class="here">this terminal</span> · ` : "";
  return here + esc([p.email, p.plan, folders].filter(Boolean).join(" · "));
}

function accountRow(p) {
  const renaming = ui.renaming === p.id;
  const title = renaming
    ? `<input id="rename" class="field" value="${esc(ui.renameValue)}" maxlength="32" spellcheck="false" autocomplete="off" aria-label="Account name" />`
    : esc(p.label);
  return `
    <div class="item acct ${p.active ? "on" : ""}" role="button" tabindex="0"
         data-act="switch" data-ctx="${p.id}" data-id="${p.id}"
         aria-label="${esc(p.label)}, ${esc(p.email)}${p.active ? ", in use" : ""}">
      <span class="dot">${esc(p.initials)}</span>
      <span class="txt"><span class="t1">${title}</span><span class="t2">${statusLine(p)}</span></span>
      ${ui.busy === p.id ? icon.spinner : ""}
    </div>`;
}

function currentRow() {
  const c = S.current;
  const title = ui.naming
    ? `<input id="name" class="field" value="${esc(ui.nameValue)}" maxlength="32" spellcheck="false" autocomplete="off" aria-label="Account name" />`
    : esc(c.email);
  const sub = ui.naming ? `Name this account, e.g. Work` : `In use · not saved${c.plan ? ` · ${esc(c.plan)}` : ""}`;
  return `
    <div class="item acct static on">
      <span class="dot">${icon.person}</span>
      <span class="txt"><span class="t1">${title}</span><span class="t2">${sub}</span></span>
      <button class="pb ${ui.naming ? "default" : ""}" data-act="${ui.naming ? "save" : "name"}">Save</button>
    </div>`;
}

function pendingRow() {
  const who = S.pendingEmail ? ` as ${esc(S.pendingEmail)}` : "";
  const sub = S.claudeFound
    ? `Finish in the ${isMac ? "Terminal" : "terminal"} window`
    : `Run <code>claude auth login</code> in a terminal`;
  return `
    <div class="item acct static">
      <span class="dot">${icon.spinner}</span>
      <span class="txt"><span class="t1">Waiting for sign-in${who}…</span><span class="t2">${sub}</span></span>
      <button class="pb" data-act="cancel-login">Cancel</button>
    </div>`;
}

function settingsView() {
  const where = isMac ? "your login Keychain" : "~/.config/claude-switch, readable only by you";
  return `
    <div class="title-row"><button class="back" data-act="back">${icon.chevron}Settings</button></div>
    <div class="sep"></div>
    <label class="item tg">Launch at Login
      <input type="checkbox" class="switch" data-act="toggle-autostart" ${S.launchAtLogin ? "checked" : ""} /></label>
    <label class="item tg">Show Name in ${isMac ? "Menu Bar" : "Panel"}
      <input type="checkbox" class="switch" data-act="toggle-label" ${S.settings.showLabelInTray ? "checked" : ""} /></label>
    <label class="item tg tg2"><span class="txt"><span class="t1">Show Terminal's Account</span><span class="t2">Menu bar follows the terminal tab in front</span></span>
      <input type="checkbox" class="switch" data-act="toggle-follow" ${S.settings.followTerminal ? "checked" : ""} /></label>
    ${
      S.terminalNotAllowed && S.settings.followTerminal
        ? `<div class="item tg tg2 static"><span class="txt"><span class="t1">Not allowed for your terminal</span><span class="t2">Turn on Claude Switch under Automation</span></span>
      <button class="pb" data-act="automation">Open Settings…</button></div>`
        : ""
    }
    <div class="item tg"><span class="txt"><span class="t1">Terminal</span></span>
      <select class="popup" data-act="terminal" aria-label="Terminal app">
        <option value="">System Default</option>
        ${S.terminals.map((t) => `<option value="${esc(t.id)}" ${S.settings.terminal === t.id ? "selected" : ""}>${esc(t.name)}</option>`).join("")}
      </select></div>
    <div class="item tg tg2"><span class="txt"><span class="t1">Start Folder</span><span class="t2">${esc(S.startFolder)}</span></span>
      ${S.settings.startFolder ? `<button class="pb" data-act="reset-folder">Reset</button>` : ""}
      <button class="pb" data-act="choose-folder">Choose…</button></div>
    <label class="item tg tg2"><span class="txt"><span class="t1">Folder Accounts</span><span class="t2">Marked folders use their own account</span></span>
      <input type="checkbox" class="switch" data-act="toggle-shell" ${S.shellIntegration ? "checked" : ""} /></label>
    <div class="sep"></div>
    <div class="about">
      <p>Right-click an account to open a terminal with it, use it in a folder, rename it or remove it. Folder accounts work in zsh and bash. ${MOD}1–${MOD}9 switch accounts.</p>
      <p>Switching changes only the account Claude Code uses. Settings, history and projects are shared. Saved sign-ins are kept in ${where}.</p>
      <p>Claude Switch ${esc(S.version)}</p>
    </div>`;
}

// ------------------------------------------------------------ window size

let lastHeight = 0;
function fit() {
  requestAnimationFrame(() => {
    const h = Math.min(Math.max(Math.ceil(document.getElementById("app").scrollHeight), 80), 640);
    if (h === lastHeight) return;
    lastHeight = h;
    appWindow.setSize(new T.dpi.LogicalSize(WIDTH, h)).catch(() => {});
  });
}

// ---------------------------------------------------------------- actions

async function switchTo(id) {
  const p = byId(id);
  if (!p || p.active || ui.busy) return;
  ui.busy = id;
  ui.hint = null;
  render();
  const ok = await call("switch_account", { id });
  ui.busy = null;
  if (ok) ui.hint = `Restart open Claude Code sessions to use ${p.label}.`;
  render();
}

async function commitRename() {
  const id = ui.renaming;
  if (!id) return;
  const value = ui.renameValue.trim();
  ui.renaming = null;
  const p = byId(id);
  if (value && p && value !== p.label) await call("rename_account", { id, label: value });
  else render();
  if (S?.highlight) call("clear_highlight");
}

function cancelRename() {
  ui.renaming = null;
  if (S?.highlight) call("clear_highlight");
  else render();
}

async function saveCurrent() {
  const label = ui.nameValue.trim();
  if (await call("save_current", { label: label || null })) ui.naming = false;
  render();
}

document.addEventListener("click", async (e) => {
  const el = e.target.closest("[data-act]");
  if (!el || el.matches("input, select")) return;
  const { act, id } = el.dataset;
  switch (act) {
    case "switch":
      if (ui.renaming === id) return;
      if (ui.renaming) await commitRename();
      return switchTo(id);
    case "name":
      ui.naming = true;
      ui.nameValue = S.current?.suggestedLabel ?? "";
      return render();
    case "save":
      return saveCurrent();
    case "add":
      ui.hint = null;
      return call("add_account", { email: null });
    case "reopen":
      return call("reopen_terminal");
    case "cancel-login":
      return call("cancel_login");
    case "settings":
      ui.view = "settings";
      return render();
    case "back":
      ui.view = "main";
      return render();
    case "choose-folder":
      ui.stay = true;
      return call("choose_start_folder", { reset: false });
    case "automation":
      return invoke("open_automation_settings");
    case "reset-folder":
      return call("choose_start_folder", { reset: true });
    case "quit":
      return invoke("quit_app");
  }
});

// Native context menu on accounts; suppress the web view's own elsewhere.
document.addEventListener("contextmenu", (e) => {
  if (e.target.matches("input")) return;
  e.preventDefault();
  const row = e.target.closest("[data-ctx]");
  if (row && ui.renaming !== row.dataset.ctx) {
    ui.error = null;
    invoke("account_menu", { id: row.dataset.ctx }).catch((err) => {
      ui.error = String(err);
      render();
    });
  }
});

document.addEventListener("change", (e) => {
  const act = e.target.dataset?.act;
  if (act === "toggle-autostart") call("set_launch_at_login", { enabled: e.target.checked });
  if (act === "toggle-label") call("set_show_label", { enabled: e.target.checked });
  if (act === "toggle-shell") call("set_shell_integration", { enabled: e.target.checked });
  if (act === "terminal") call("set_terminal", { terminal: e.target.value || null });
  if (act === "toggle-follow") call("set_follow_terminal", { enabled: e.target.checked });
});

document.addEventListener("input", (e) => {
  if (e.target.id === "rename") ui.renameValue = e.target.value;
  if (e.target.id === "name") ui.nameValue = e.target.value;
});

document.addEventListener(
  "blur",
  (e) => {
    if (rendering) return;
    if (e.target.id === "rename" && ui.renaming) commitRename();
  },
  true
);

function moveFocus(step) {
  const items = [...document.querySelectorAll("#app .item:not(.static), #app .pb")];
  if (!items.length) return;
  const i = items.indexOf(document.activeElement);
  const next = items[(i + step + items.length) % items.length] ?? items[0];
  next.focus();
}

document.addEventListener("keydown", (e) => {
  const mod = isMac ? e.metaKey : e.ctrlKey;
  const id = e.target.id;

  if (id === "rename" || id === "name") {
    if (e.key === "Enter") {
      e.preventDefault();
      id === "rename" ? commitRename() : saveCurrent();
    } else if (e.key === "Escape") {
      e.preventDefault();
      if (id === "rename") cancelRename();
      else {
        ui.naming = false;
        render();
      }
    }
    return;
  }
  if (e.key === "Escape") {
    e.preventDefault();
    if (ui.view !== "main") {
      ui.view = "main";
      render();
    } else invoke("hide_window");
    return;
  }
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    moveFocus(e.key === "ArrowDown" ? 1 : -1);
    return;
  }
  if (mod && e.key.toLowerCase() === "q") {
    e.preventDefault();
    invoke("quit_app");
    return;
  }
  if (mod && e.key === ",") {
    e.preventDefault();
    ui.view = "settings";
    render();
    return;
  }
  if (mod && /^[1-9]$/.test(e.key) && S) {
    e.preventDefault();
    const p = S.profiles[Number(e.key) - 1];
    if (p) switchTo(p.id);
    return;
  }
  if ((e.key === "Enter" || e.key === " ") && e.target.dataset?.act === "switch") {
    e.preventDefault();
    switchTo(e.target.dataset.id);
  }
});

// ------------------------------------------------------------------- boot

T.event.listen("state-changed", load);
T.event.listen("notice", (e) => {
  if (e.payload.kind === "error") ui.error = e.payload.message;
  else ui.hint = e.payload.message;
  render();
});
T.event.listen("begin-rename", (e) => {
  const p = byId(e.payload);
  if (!p) return;
  ui.view = "main";
  ui.renaming = p.id;
  ui.renameValue = p.label;
  render();
});
T.event.listen("popover-shown", () => {
  ui.error = null;
  ui.hint = null;
  if (!ui.renaming && !ui.naming && !ui.stay) ui.view = "main";
  ui.stay = false;
  load();
});

window.addEventListener("DOMContentLoaded", load);
