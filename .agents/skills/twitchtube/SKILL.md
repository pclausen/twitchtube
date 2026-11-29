---
name: twitchtube
description: Project-specific handoff for the TwitchTube Rust/Tauri browser. Use when resuming implementation, debugging it, or adding YouTube support in this repository.
---

# TwitchTube

Read `PLAN.md` in the repository root before doing anything else. It is the agreed specification. The decisions below were settled by an explicit grilling round; do not re-litigate them unless the user asks.

## Status

Implementation covers phases 0–5 of `PLAN.md`: Tauri shell, tab engine, chrome UI, popups/error page, per-tab mute and background visibility. Automated checks pass; the manual matrix in `PLAN.md` still needs a human on Windows.

## Environment facts

- Windows only for v1.
- Rust `1.100.1` and WebView2 Runtime `158` are installed.
- `cargo tauri` CLI may need installing: `cargo install tauri-cli --version '^2'`.
- Workspace started empty; no git repository unless one has been added later.

## Settled decisions

- Rust + **Tauri 2** with the `unstable` Cargo feature; pin Tauri to `~2.13`.
- Native Windows titlebar; custom chrome webview occupies the top **88 px** (36 px tab strip + 52 px toolbar).
- Chrome UI is plain HTML/CSS/vanilla JS, no npm/Vite/React.
- One content webview per tab; inactive tabs are hidden, not destroyed.
- Chrome webview is added **last** so it paints above content webviews.
- Shared, persistent WebView2 profile; login survives tabs and restarts. Open tabs are **not** restored.
- Startup tab is `https://www.twitch.tv`. No domain blocker in v1.
- Tab titles come from document title, fallback `"Twitch"`.
- Closing the last tab opens a fresh Twitch tab.
- Address bar shows the full URL, no suggestions; small loading indicator in active tab.
- Back = `history.back()` plus a `canGoBack` flag. Tauri `Webview` has no native `go_back()`.
- Reload = `webview.reload()`.
- Popups: `on_new_window` returns `Deny`, emits `open-tab`, chrome calls `create_tab`. `Allow` is the fallback if Twitch login needs `window.opener`.
- Resize: recompute bounds manually; do **not** use `set_auto_resize`.
- Shortcuts: `Ctrl/Cmd+T`, `Ctrl/Cmd+W`, `Ctrl/Cmd+R`, `Alt+Left`.
- Per-tab speaker button mutes all audio from that tab; clicking it does not activate the tab; several tabs may be unmuted at once. Mute is session-only.
- Inactive tabs, and the active tab while minimized, keep audio but do not render video; visibility is automatic, with no settings or shortcut.
- Single window; no fullscreen, settings, forward button, adblock, extensions, auto-update, signing, or CI.
- App name **TwitchTube**; default icon acceptable.
- Tests: manual matrix plus unit tests for URL/tab-state helpers only.

## File map

```text
Cargo.toml        tauri = { version = "~2.13", features = ["unstable"] }; Windows-only webview2-com/windows-core
build.rs          tauri_build::build()
tauri.conf.json   app.windows = [], withGlobalTauri = true, frontendDist = "../ui"
src/main.rs       Tauri builder, host window, chrome webview, resize/focus handler
src/tabs.rs       TabsState: create/activate/close/relayout/sync_visibility/snapshot, callbacks, COM mute helper
src/commands.rs   #[tauri::command] wrappers called by chrome, including set_tab_muted
src/urls.rs       SiteConfig, normalize(), unit tests
ui/index.html     tab strip + toolbar markup
ui/chrome.css     dark chrome styling
ui/chrome.js      window.__TAURI__.core.invoke / event.listen
```

## Key implementation notes

- Create webviews in **async commands** or a separate thread. Creating them from synchronous commands/event handlers can deadlock WebView2 on Windows.
- `TabsState` is Tauri-managed as `Mutex<TabsState>`.
- Maintain an `order: Vec<TabId>` alongside the map so tab order and neighbour-after-close are deterministic.
- Webview callbacks must not lock `TabsState` while `create_tab` is still holding it. Create the webview outside the lock, insert afterwards; callbacks that find no tab should no-op.
- Use the same `data_directory` and fixed 16-byte `profile_identifier` for every tab.
- `relayout()` must tolerate the chrome webview not existing yet during startup.
- Bounds use `LogicalPosition` / `LogicalSize`; convert physical window size via `scale_factor()`.
- Invalid URL input loads a minimal error page via `document.write()` with a Retry button that calls `location.reload()`. Network-level failures are left to the OS webview's own error page unless native navigation-error hooks are added later.
- Mute uses `ICoreWebView2_8::SetIsMuted` (`webview2-com 0.39`, `windows-core 0.62`). `with_webview` runs the COM call on the UI thread and cannot return a value, so the helper sends its result back through an `mpsc` channel. Do not hold the `TabsState` lock across it.
- `sync_visibility()` shows a webview only when its tab is active and the window is not minimized; it is called from `relayout()`, which runs after insert, activation, close, resize, DPI and focus changes. Hidden webviews keep audio; no `TrySuspend` or CSS hiding tricks.

## Rust ⇄ chrome contract

Commands: `list_tabs`, `create_tab(url?)`, `close_tab(id)`, `activate_tab(id)`, `navigate(id, url)`, `reload(id)`, `go_back(id)`, `set_tab_muted(id, muted)`.

Events emitted only to webview label `chrome`:

- `tabs-changed` — full tab list.
- `tab-updated` — `{ id, title, url, loading, canGoBack, muted }`.
- `active-tab-changed` — active id.
- `open-tab` — URL from `window.open`; chrome responds by calling `create_tab`.

`TabInfo` fields are camelCase via `#[serde(rename_all = "camelCase")]`.

## Gotchas

- Tauri multi-webview is `unstable`; keep all webview lifecycle code inside `src/tabs.rs`.
- `NewWindowResponse::Create` expects a `WebviewWindow`, not a child webview — that is why popups use `Deny` + event instead.
- `Webview::eval("history.back()")` bypasses CSP in WebView2, but cannot report true history length; the flag is intentionally approximate.
- `emit_to("chrome", ...)` may fail during startup before the chrome webview exists; ignore the error.
- `WindowEvent` has no minimized/restored variant on Windows; `Focused(_)` is used to re-run visibility checks on minimize/restore.

## Verification

```powershell
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo tauri dev
cargo tauri build
```

Manual matrix is in `PLAN.md`; check Twitch video/sound, login persistence, tab switching, address bar, back/reload, resize/DPI, popups, last-tab behaviour, error page, per-tab mute, clicking mute without switching tabs, background audio without video, minimized-window audio, and mute reset on restart.

## Adding YouTube later

Add a `SiteConfig` for `https://www.youtube.com` in `src/urls.rs`. Keep the same tab engine and chrome UI. Allow `accounts.google.com` / `youtu.be` only if a strict allowlist is introduced. Test Widevine playback in WebView2.
