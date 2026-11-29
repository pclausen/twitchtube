# TwitchTube

> **Test project — not maintained.** This repository is an experiment and is **not maintained**. Issues and pull requests are not guaranteed to be reviewed or answered. Fork it if you want to build on it.

> **AI-generated code.** This project is mostly *vibecoded* with AI tools — primarily [OpenCode](https://opencode.ai/) and GitHub Copilot, along with other AI assistants. Expect rough edges, inconsistent style, and unverified behaviour. Use it as a playground, not as production software.

TwitchTube is a small Windows-first desktop browser built with [Tauri 2](https://tauri.app/) and Rust. It opens Twitch by default and uses a thin native shell around the system WebView2 runtime — it is not a browser engine built from scratch.

## Status

| | |
|---|---|
| Maintenance | **None** — test project only |
| Platform | Windows |
| Stability | Experimental; known issues remain (see [ISSUES.md](ISSUES.md)) |
| Origin | Mostly AI-generated (OpenCode, GitHub Copilot and other AI tools) |

## Features

- Multiple tabs, each with its own address bar, back/reload buttons and mute control
- Background tabs keep audio playing while video rendering stops
- Shared session persisted across restarts
- Popups open as new in-app tabs
- Built-in error page with Retry
- Keyboard shortcuts: `Ctrl/Cmd+T`, `Ctrl/Cmd+W`, `Ctrl/Cmd+R`, `Alt+Left`
- Plain HTML/CSS/vanilla JS browser chrome (no npm, Vite or React)

YouTube support was designed for but is not shipped; v1 is Twitch only.

## Requirements

- Rust 1.77.2 or newer (the project was developed with 1.100.1)
- Windows with the [WebView2 runtime](https://developer.microsoft.com/microsoft-edge/webview2/) installed
- Tauri CLI v2: `cargo install tauri-cli --version '^2'`

## Build and run

```powershell
cargo tauri dev     # run in development mode
cargo tauri build   # build an unsigned Windows bundle
```

The frontend is served from the `ui/` directory (`frontendDist` in `tauri.conf.json`); there is no separate frontend build step.

## Tests

```powershell
cargo test
node --test ui/chrome.test.mjs
```

Manual testing is still required for browser behaviour — see the test matrix in [PLAN.md](PLAN.md).

## Repository layout

| Path | Contents |
|---|---|
| `src/` | Rust application: commands, tab management and URL helpers |
| `ui/` | Browser chrome: `index.html`, `chrome.css`, `chrome.js` and tests |
| `PLAN.md` | Original implementation plan and design decisions |
| `ISSUES.md` | Known issues and feature ideas |
| `tauri.conf.json` | Tauri app configuration |
| `icons/` | App icon assets |

## License

Released under the [MIT License](LICENSE). This is an unmaintained test project; the license is provided as-is, without support or warranty.
