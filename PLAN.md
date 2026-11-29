# TwitchTube — Implementation Plan

## Goal

Build a small Windows desktop browser, written in Rust, that browses Twitch by default. It supports multiple tabs, each with its own address bar, back and reload buttons, and its own mute control. Background tabs keep playing audio without rendering video. The design keeps the door open for YouTube later, but v1 ships Twitch only.

This is a thin native shell around the OS webview, not a browser engine built from scratch.

---

## Environment facts

- Workspace: `E:\peter\gitrepos\twitchtube`
- Currently empty apart from `.agents/` and `skills-lock.json`; not a git repo; no `Cargo.toml`.
- Rust and Cargo installed: `1.100.1`.
- WebView2 Runtime installed: `158.0.4370.45`.
- `cargo tauri` CLI is **not** installed; install it during setup:

  ```powershell
  cargo install tauri-cli --version '^2'
  ```

---

## Agreed decisions

| Area | Decision |
|---|---|
| OS | Windows first |
| Site policy | Twitch is the start page; no strict domain blocker in v1 |
| Session | Shared across tabs and persisted across restarts |
| YouTube | Designed for via config, shipped later |
| Architecture | Tauri 2 multi-webview with `unstable`, validated by a spike |
| Window shell | Native Windows titlebar; custom toolbar below it |
| Chrome UI | Plain HTML/CSS/vanilla JS, no npm/Vite/React |
| Toolbar height | 88 px = 36 px tab strip + 52 px toolbar |
| Tab strip | Horizontal scroll, `+` button, no wrapping |
| Address bar | Full URL, no suggestions, small loading indicator in active tab |
| Last tab | Closing it opens a fresh Twitch tab |
| Tab titles | Live document title, fallback `"Twitch"` |
| Back | `history.back()` + per-tab `can_go_back` flag |
| Popups | `Deny` + `open-tab` event -> new in-app tab; `Allow` fallback if login breaks |
| Resize | Manual bounds recalculation; no `set_auto_resize` |
| Load errors | Built-in error page with Retry |
| Shortcuts | `Ctrl/Cmd+T`, `Ctrl/Cmd+W`, `Ctrl/Cmd+R`, `Alt+Left`; no mute shortcut in v1 |
| Per-tab mute | Speaker icon in every tab, next to close; mutes all audio from that tab; clicking it does not activate the tab; several tabs may be unmuted at once |
| Mute persistence | In-memory only; open tabs are not restored, so mute state resets on restart |
| Background audio | Inactive tabs, and the active tab while the window is minimized, keep audio and stop rendering video; automatic, no settings UI |
| Scope | Single window; no fullscreen, settings, forward, adblock, extensions, auto-update, signing, or CI |
| Tests | Manual matrix + unit tests for URL/tab-state helpers |
| App name | TwitchTube; default Tauri icon |
| Packaging | `cargo tauri dev` + unsigned `cargo tauri build` |

---

## Architecture

### Why Tauri 2

Tauri 2 can host several webviews in one native window via `Window::add_child` behind the `unstable` Cargo feature. That lets the browser chrome be a normal HTML/CSS webview while each tab is an independent webview with its own navigation state.

Raw `wry` would also work (`build_as_child`, `reload`, `go_back`, `can_go_back`, `url`), but would require a separate native UI toolkit for the tab strip and address bar. Tauri is the smaller first build.

### Layout

```text
+-------------------------------------------+
| Native Windows titlebar                  |
+-------------------------------------------+
| Chrome webview: 88 px                     |
|   tab strip (36 px)                       |
|   back / reload / address bar (52 px)     |
+-------------------------------------------+
| Active content webview (Twitch)           |
|   y = 88, height = client height - 88     |
+-------------------------------------------+
```

- Every tab gets its own child webview. Inactive ones are `hide()`n, not destroyed.
- The chrome webview is added **last** so it paints above content webviews.
- On window resize / DPI change, recompute bounds manually using the window scale factor.

### State

Rust owns all tab state via Tauri managed state:

```rust
struct TabsState {
    tabs: HashMap<TabId, Tab>,
    next_id: u64,
    active: Option<TabId>,
}

struct Tab {
    label: String,          // "tab-1", "tab-2", ...
    webview: Webview,       // Tauri 2 Webview is Send + Sync
    title: String,
    url: String,
    loading: bool,
    can_go_back: bool,
    muted: bool,            // per-tab audio state; session-only
}
```

`TabInfo` sent to chrome mirrors these fields plus `active`, camelCased (`canGoBack`, `muted`).

The chrome webview never owns navigation state; it renders events from Rust and calls commands back into Rust.

---

## Project structure

```text
twitchtube/
  Cargo.toml
  build.rs
  tauri.conf.json
  capabilities/
    default.json   # grant core event permissions to the chrome webview
  src/
    main.rs        # Tauri builder, setup, command registration
    tabs.rs        # Tab registry, webview lifecycle, relayout
    commands.rs    #[tauri::command] handlers called by chrome
    urls.rs        # SiteConfig, URL normalization, unit tests
  ui/
    index.html     # tab strip + toolbar markup
    chrome.css
    chrome.js      # vanilla JS using window.__TAURI__
  icons/
  PLAN.md
```

Key config values:

- Dependency: `tauri = { version = "~2.13", features = ["unstable"] }`
- `app.withGlobalTauri = true`
- `build.frontendDist = "../ui"`
- No startup window in `tauri.conf.json`; create the host window programmatically in `setup()`.
- Keep the host window hidden until the initial Twitch tab and chrome webview are ready, then show and activate that tab.

---

## Phase 0 — Spike

Validate the risky assumption before writing the real app.

1. Create an empty Tauri window in `setup()` with `WindowBuilder`.
2. Add one child webview loading `https://www.twitch.tv`.
3. Add a second child webview in the top 88 px loading a local HTML file.
4. Verify:
   - Chrome webview paints above the content webview.
   - Content starts below the chrome.
   - Resize keeps both correctly positioned.
   - Twitch video plays with sound.
   - Login persists when a tab is closed and recreated.

If this fails, fall back to raw `wry` plus a native chrome, keeping the same `TabsState` design isolated in `src/tabs.rs`.

---

## Phase 1 — Scaffold

- Install the Tauri CLI.
- Create `Cargo.toml`, `build.rs`, `tauri.conf.json`.
- Create `src/main.rs`, `src/tabs.rs`, `src/commands.rs`, `src/urls.rs`.
- Create `ui/index.html`, `ui/chrome.css`, `ui/chrome.js`.
- Set `withGlobalTauri: true` so `chrome.js` can call:

  ```js
  window.__TAURI__.core.invoke(...)
  window.__TAURI__.event.listen(...)
  ```

- Confirm `cargo tauri dev` opens a blank host window and the chrome webview.

---

## Phase 2 — Tab engine

Implement `TabsState` and these operations in `src/tabs.rs`:

| Operation | Behaviour |
|---|---|
| `create_tab(url)` | Allocate id/label, build webview, add as child below toolbar, register callbacks |
| `activate_tab(id)` | Show active, hide others, focus active, emit `active-tab-changed` |
| `close_tab(id)` | Close webview, remove state, activate neighbour; if last, create fresh Twitch tab |
| `relayout()` | Recompute chrome + active content bounds on resize / scale change |

Webview builder settings:

- `WebviewBuilder::new(label, WebviewUrl::External(url))`
- `.data_directory(...)` under app data
- `.profile_identifier(FIXED_UUID)` for shared, persistent login
- `.browser_accelerator_keys(true)`
- `.on_page_load(...)` -> update `url` and `loading`
- `.on_document_title_changed(...)` -> update `title`
- `.on_new_window(...)` -> intercept popups

Create webviews from async commands or a spawned thread to avoid the documented WebView2 deadlock when creating from synchronous handlers.

---

## Phase 3 — Chrome UI and commands

### Rust commands in `src/commands.rs`

| Command | Purpose |
|---|---|
| `list_tabs()` | Hydrate UI on startup |
| `create_tab(url?)` | New tab; defaults to `https://www.twitch.tv` |
| `close_tab(id)` | Close tab |
| `activate_tab(id)` | Switch tab |
| `navigate(id, url)` | Address bar navigation |
| `reload(id)` | `webview.reload()` |
| `go_back(id)` | `webview.eval("if (history.length > 1) history.back()")` |
| `set_tab_muted(id, muted)` | Mute/unmute all audio from one tab (Phase 5) |

Register with:

```rust
.invoke_handler(tauri::generate_handler![...])
```

### Rust -> chrome events

- `tabs-changed` — full tab list after create/close.
- `tab-updated` — `{ id, title, url, loading, canGoBack, muted }`.
- Both `tabs-changed` and `tab-updated` carry `muted` so the speaker icon can update without a separate event.
- `active-tab-changed` — active tab id.
- `capabilities/default.json` grants `core:event:default` to the `chrome` webview so it can subscribe to these events.

Emit only to the chrome webview label.

### Chrome UI behaviour

- Render tab buttons with title + mute (speaker) button + close button.
- The mute button calls `set_tab_muted(id, !tab.muted)` and stops propagation so it does not activate the tab.
- `+` button calls `create_tab`.
- Address bar shows active tab's full URL; Enter calls `navigate`.
- Back button calls `go_back`; reload button calls `reload`.
- Small loading indicator in the active tab while `loading == true`.
- Keyboard shortcuts:
  - `Ctrl/Cmd+T` — new tab
  - `Ctrl/Cmd+W` — close tab
  - `Ctrl/Cmd+R` — reload
  - `Alt+Left` — back

### URL config in `src/urls.rs`

```rust
pub struct SiteConfig {
    pub start_url: &'static str,
    // future: allowed_hosts, login_hosts
}

pub const TWITCH: SiteConfig = SiteConfig {
    start_url: "https://www.twitch.tv",
};

pub fn normalize(input: &str) -> String {
    let input = input.trim();
    if input.is_empty() {
        return TWITCH.start_url.to_string();
    }
    if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{}", input)
    }
}
```

No domain blocker in v1. Adding YouTube later is a new `SiteConfig` plus any desired allowlist logic.

---

## Phase 4 — Popups, errors, persistence polish

### Popups

`on_new_window` behavior:

1. Primary: return `NewWindowResponse::Deny`, emit `open-tab` with the URL to chrome, let chrome call `create_tab`.
2. Fallback: return `NewWindowResponse::Allow` if Twitch login turns out to require `window.opener`.

### Load errors

On a failed top-level load, call `webview.load_html(...)` with a minimal error page:

- Text: "Could not load this page."
- Button: **Retry** -> calls `reload` for that tab.

### Session

- All tabs share one `data_directory` and one fixed 16-byte `profile_identifier`.
- Login persists across tabs and restarts.
- Open tabs are **not** restored; startup always opens one Twitch tab.

---

## Phase 5 — Per-tab mute and background audio

Accepted behaviour (grilling round, 2026-11-29):

- Every tab has a speaker button that mutes/unmutes **all** audio from that tab.
- The button sits in the 36 px tab strip next to the close button, is always visible, and clicking it does not activate the tab.
- Multiple tabs may be unmuted at once; switching tabs never auto-mutes another tab.
- Mute state is in-memory only and resets on restart (open tabs are not restored).
- The background behaviour is automatic: no settings screen and no new keyboard shortcut.
- It applies to inactive tabs and to the active tab while the window is minimized.
- Video suppression applies to every background tab, muted or not, and is generic — it does not depend on the site loaded.

### Native mute via WebView2 COM

Tauri 2.13 exposes no mute method on `Webview`. On Windows, use the existing `Webview::with_webview` escape hatch:

1. `PlatformWebview::controller()` → `ICoreWebView2Controller`.
2. `controller.CoreWebView2()` → `ICoreWebView2`.
3. Cast to `ICoreWebView2_8` (`windows_core::Interface::cast`).
4. Call `SetIsMuted(bool)`; read back with `IsMuted(&mut BOOL)` for verification.

Add `webview2-com = "0.39"` and `windows-core = "0.62"` as Windows-only dependencies in `Cargo.toml` (matching the versions already resolved through `wry`), and keep the COM helper inside `src/tabs.rs` so all webview-internal access stays in one module.

`set_tab_muted(id, muted)` updates `Tab.muted`, applies the COM call, and emits the updated tab state. Newly created tabs start unmuted. If the COM call fails, do not silently keep an out-of-sync `muted` flag — surface the error through the normal command error path.

### Background audio / no video rendering

- `activate_tab` already calls `hide()` on inactive tabs. On Windows that maps to WebView2 `SetIsVisible(false)` plus `ShowWindow(SW_HIDE)`: the webview is not painted, and WebView2 documents CPU/memory benefits and throttling for hidden pages. Audio continues. This is the mechanism that satisfies "audio, but no rendered video" — no DOM manipulation is required for the rendering part.
- Move visibility decisions into one `sync_visibility()` helper called after activation, insertion, and on resize/scale-factor events. A webview is shown only when its tab is active **and** `window.is_minimized()` is false; every other webview is hidden. This covers the minimized-window case without adding a window event.
- Do **not** call `TrySuspend` on an unmuted background tab: it pauses script timers and reduces CPU, but also stops audio. Keep it out of v1.
- Do **not** treat CSS `display:none` / `visibility:hidden` on `<video>` as a way to stop decoding. The HTML media spec does not make CSS visibility a playback condition, and neither Twitch nor YouTube exposes a generic audio-only API. If profiling later shows decoding is still costly, that is a separate best-effort experiment, not a promised part of this phase.

### Verification for this phase

- `cargo check` / `cargo clippy` with the new COM dependencies.
- Manual checks 12–16 in the verification matrix.

---

## Phase 6 — Verification

### Automated

```powershell
cargo check
cargo clippy
cargo tauri dev
cargo tauri build
```

Unit tests only in:

- `src/urls.rs` — `normalize()` cases.
- `src/tabs.rs` — pure helpers such as id allocation and neighbour selection after close.

### Manual matrix on Windows

1. Launch opens `https://www.twitch.tv`.
2. Video plays with sound.
3. Log in once; a new tab is already logged in.
4. Restart app; still logged in.
5. `Ctrl+T` opens a second tab; each tab has independent address-bar state and playback.
6. Typing `youtube.com` navigates normally, proving the generic path for later YouTube support.
7. Back/reload affect only the active tab.
8. Resize and DPI changes keep content below the toolbar.
9. Closing the active tab activates a neighbour; closing the last tab opens a fresh Twitch tab.
10. Popups/login flow behave acceptably.
11. A bad URL shows the error page; Retry works.
12. Muting one tab stops only that tab's audio; several tabs can be unmuted at once.
13. Clicking a tab's speaker icon does not switch to that tab.
14. An unmuted background tab keeps playing audio while its video is not rendered; switching back restores the picture.
15. Minimize the window with audio playing: sound continues, nothing is rendered, and restoring repaints the active tab.
16. Mute state survives tab switches but resets after a restart; newly created tabs start unmuted.

---

## Risks and mitigations

| Risk | Mitigation |
|---|---|
| Tauri multi-webview is behind `unstable` and may change | Pin Tauri to `~2.13`; isolate all webview lifecycle code in `src/tabs.rs`; start with Phase 0 spike |
| `Webview` has no native `go_back()` | Use `history.back()` + `can_go_back` flag; upgrade to platform-specific `GoBack` later if needed |
| Twitch login popups may need `window.opener` | Use `Deny` + `open-tab` primary path; keep `Allow` fallback |
| Z-order / resize bugs with child webviews | Add chrome last; recompute bounds manually; test at 100/125/150% DPI |
| WebView2 runtime missing on another machine | v1 targets this machine, where runtime `158` is verified; no bootstrapper included |
| YouTube DRM | WebView2 on Windows supports Widevine; Linux WebKitGTK generally does not — another reason to stay Windows-first |
| No Tauri mute API | Use the WebView2 COM `ICoreWebView2_8::SetIsMuted` path in Phase 5; validate on the installed runtime before relying on it |
| Hidden webview stops painting but not necessarily video decode | Accept that WebView2 has no audio-only switch; `TrySuspend` is rejected because it kills audio, and CSS hiding is not a playback control |

---

## Later: adding YouTube

- Add a `SiteConfig` for `https://www.youtube.com`.
- Optionally allow `accounts.google.com` and `youtu.be` if a strict allowlist is introduced.
- Test Widevine playback in WebView2.
- Reuse the same tab engine, chrome UI, and command set unchanged.
