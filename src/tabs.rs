use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{
    webview::{NewWindowResponse, PageLoadEvent, WebviewBuilder},
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Rect, Url, Webview, WebviewUrl,
    Window,
};

use crate::{urls, CHROME_LABEL, TOOLBAR_HEIGHT};

pub type TabId = u64;

const PROFILE_ID: [u8; 16] = [
    0x9f, 0x1a, 0x2b, 0x3c, 0x4d, 0x5e, 0x6f, 0x70, 0x81, 0x92, 0xa3, 0xb4, 0xc5, 0xd6, 0xe7,
    0xf8,
];

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub muted: bool,
    pub active: bool,
}

pub struct Tab {
    pub label: String,
    pub webview: Webview,
    pub title: String,
    pub url: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub muted: bool,
    /// Mirrors the WebView2 visibility state so sync_visibility can avoid
    /// redundant show/hide calls.
    visible: bool,
}

/// Everything needed to create a webview without holding the tab-state lock.
#[derive(Clone)]
pub struct TabContext {
    pub handle: AppHandle,
    pub window: Window,
    pub data_dir: PathBuf,
}

/// A reserved tab id and target, ready for webview creation.
pub struct PendingTab {
    pub id: TabId,
    pub label: String,
    pub target: String,
    pub parsed: Url,
}

impl Tab {
    fn to_info(&self, id: TabId, active: bool) -> TabInfo {
        TabInfo {
            id,
            title: self.title.clone(),
            url: self.url.clone(),
            loading: self.loading,
            can_go_back: self.can_go_back,
            muted: self.muted,
            active,
        }
    }
}

pub struct TabsState {
    handle: AppHandle,
    window: Window,
    data_dir: PathBuf,
    tabs: HashMap<TabId, Tab>,
    order: Vec<TabId>,
    next_id: TabId,
    active: Option<TabId>,
}

impl TabsState {
    pub fn new(handle: AppHandle, window: Window, data_dir: PathBuf) -> Self {
        Self {
            handle,
            window,
            data_dir,
            tabs: HashMap::new(),
            order: Vec::new(),
            next_id: 1,
            active: None,
        }
    }

    /// Clone the handles needed to build webviews outside the state lock.
    pub fn context(&self) -> TabContext {
        TabContext {
            handle: self.handle.clone(),
            window: self.window.clone(),
            data_dir: self.data_dir.clone(),
        }
    }

    /// Reserve an id and validate the target URL. No webview is created here.
    pub fn prepare_tab(&mut self, url: Option<String>) -> Result<PendingTab, String> {
        let id = self.next_id;
        self.next_id += 1;
        let label = format!("tab-{id}");
        let target = urls::normalize(&url.unwrap_or_else(|| urls::start_url().to_string()));
        let parsed = Url::parse(&target).map_err(|e| format!("invalid URL {target:?}: {e}"))?;
        Ok(PendingTab {
            id,
            label,
            target,
            parsed,
        })
    }

    /// Register a webview that was built while the state lock was released.
    pub fn insert_tab(&mut self, pending: PendingTab, webview: Webview) -> Result<TabInfo, String> {
        let tab = Tab {
            label: pending.label,
            webview,
            title: "Twitch".to_string(),
            url: pending.target,
            loading: true,
            can_go_back: false,
            muted: false,
            visible: false,
        };
        let info = tab.to_info(pending.id, true);

        self.tabs.insert(pending.id, tab);
        self.order.push(pending.id);
        self.active = Some(pending.id);
        self.relayout()?;
        self.emit_tabs();
        Ok(info)
    }

    pub fn activate_tab(&mut self, id: TabId) -> Result<(), String> {
        if !self.tabs.contains_key(&id) {
            return Err(format!("unknown tab {id}"));
        }

        self.active = Some(id);

        // relayout() calls sync_visibility(), which shows this tab and hides
        // every other one. Focus only afterwards, and never while minimized.
        self.relayout()?;
        if !self.window.is_minimized().map_err(|e| e.to_string())? {
            if let Some(tab) = self.tabs.get(&id) {
                tab.webview.set_focus().map_err(|e| e.to_string())?;
            }
        }
        self.emit_tabs();
        Ok(())
    }

    /// Close a tab. Returns `true` when the last tab was closed and the caller
    /// must create a fresh one (outside the state lock).
    pub fn close_tab(&mut self, id: TabId) -> Result<bool, String> {
        if !self.tabs.contains_key(&id) {
            return Ok(false);
        }

        let was_active = self.active == Some(id);
        let outcome = close_outcome(&self.order, self.active.unwrap_or(id), id);

        if let Some(tab) = self.tabs.remove(&id) {
            tab.webview.close().map_err(|e| e.to_string())?;
        }
        self.order.retain(|&tab_id| tab_id != id);

        let next_active = match outcome {
            CloseOutcome::Activate(next) => next,
            CloseOutcome::Exit => {
                self.active = None;
                return Ok(true);
            }
        };

        self.active = Some(next_active);
        if was_active {
            if let Some(active) = self.active {
                // activate_tab() emits the updated tab list itself.
                self.activate_tab(active)?;
                return Ok(false);
            }
        }

        self.relayout()?;
        self.emit_tabs();
        Ok(false)
    }

    pub fn navigate(&mut self, id: TabId, input: &str) -> Result<(), String> {
        let target = urls::normalize(input);
        let parsed = match Url::parse(&target) {
            Ok(url) => url,
            Err(_) => {
                self.load_error_page(id, &target)?;
                return Ok(());
            }
        };

        let tab = self
            .tabs
            .get_mut(&id)
            .ok_or_else(|| format!("unknown tab {id}"))?;
        tab.webview.navigate(parsed).map_err(|e| e.to_string())?;
        tab.url = target;
        tab.loading = true;
        tab.can_go_back = true;
        let info = tab.to_info(id, self.active == Some(id));
        self.emit_tab(info);
        Ok(())
    }

    pub fn go_back(&mut self, id: TabId) -> Result<(), String> {
        let tab = self
            .tabs
            .get_mut(&id)
            .ok_or_else(|| format!("unknown tab {id}"))?;
        tab.webview
            .eval("if (window.history && history.length > 1) { history.back(); }")
            .map_err(|e| e.to_string())?;
        let info = tab.to_info(id, self.active == Some(id));
        self.emit_tab(info);
        Ok(())
    }

    pub fn webview_for(&self, id: TabId) -> Option<Webview> {
        self.tabs.get(&id).map(|tab| tab.webview.clone())
    }

    /// Record the mute value that was successfully applied to WebView2.
    pub fn record_muted(&mut self, id: TabId, muted: bool) -> Result<TabInfo, String> {
        let tab = self
            .tabs
            .get_mut(&id)
            .ok_or_else(|| format!("unknown tab {id}"))?;
        tab.muted = muted;
        let info = tab.to_info(id, self.active == Some(id));
        self.emit_tab(info.clone());
        Ok(info)
    }

    /// Only the active tab paints, and never while the window is minimized.
    /// Hidden WebView2 webviews keep playing audio but stop rendering video.
    fn sync_visibility(&mut self) -> Result<(), String> {
        let minimized = self.window.is_minimized().map_err(|e| e.to_string())?;

        for (&id, tab) in self.tabs.iter_mut() {
            let visible = self.active == Some(id) && !minimized;
            if tab.visible == visible {
                continue;
            }
            if visible {
                tab.webview.show().map_err(|e| e.to_string())?;
            } else {
                tab.webview.hide().map_err(|e| e.to_string())?;
            }
            tab.visible = visible;
        }

        Ok(())
    }

    pub fn relayout(&mut self) -> Result<(), String> {
        self.sync_visibility()?;

        let size = self.window.inner_size().map_err(|e| e.to_string())?;
        let scale = self.window.scale_factor().unwrap_or(1.0).max(0.1);
        let width = (size.width as f64 / scale).max(1.0);
        let height = (size.height as f64 / scale).max(TOOLBAR_HEIGHT + 1.0);
        let content_height = height - TOOLBAR_HEIGHT;

        if let Some(chrome) = self.handle.get_webview(CHROME_LABEL) {
            chrome
                .set_bounds(Rect {
                    position: LogicalPosition::new(0.0, 0.0).into(),
                    size: LogicalSize::new(width, TOOLBAR_HEIGHT).into(),
                })
                .map_err(|e| e.to_string())?;
        }

        if let Some(active) = self.active {
            if let Some(tab) = self.tabs.get(&active) {
                tab.webview
                    .set_bounds(Rect {
                        position: LogicalPosition::new(0.0, TOOLBAR_HEIGHT).into(),
                        size: LogicalSize::new(width, content_height).into(),
                    })
                    .map_err(|e| e.to_string())?;
            }
        }

        Ok(())
    }

    /// wry raises every newly added child HWND to `HWND_TOP`. The chrome
    /// webview is added last at startup, but a tab created afterwards would
    /// cover it and swallow clicks on its buttons. Put chrome back on top.
    pub fn raise_chrome(&self) -> Result<(), String> {
        #[cfg(windows)]
        {
            use std::sync::mpsc;
            use std::time::Duration;

            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
            };

            let Some(chrome) = self.handle.get_webview(CHROME_LABEL) else {
                return Ok(());
            };
            let (tx, rx) = mpsc::channel();
            chrome
                .with_webview(move |platform| {
                    // HWND is not Send, so move the raw address through the channel.
                    let result: Result<isize, String> = (|| unsafe {
                        let mut hwnd = HWND::default();
                        platform
                            .controller()
                            .ParentWindow(&mut hwnd)
                            .map_err(|e| e.to_string())?;
                        Ok(hwnd.0 as isize)
                    })();
                    let _ = tx.send(result);
                })
                .map_err(|e| e.to_string())?;
            let hwnd = rx
                .recv_timeout(Duration::from_secs(5))
                .map_err(|e| format!("chrome handle lookup timed out: {e}"))??;
            let hwnd = HWND(hwnd as *mut std::ffi::c_void);
            unsafe {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOOWNERZORDER | SWP_NOSIZE,
                )
            }
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Vec<TabInfo> {
        self.order
            .iter()
            .filter_map(|&id| {
                self.tabs
                    .get(&id)
                    .map(|tab| tab.to_info(id, self.active == Some(id)))
            })
            .collect()
    }

    fn load_error_page(&mut self, id: TabId, url: &str) -> Result<(), String> {
        let tab = self
            .tabs
            .get_mut(&id)
            .ok_or_else(|| format!("unknown tab {id}"))?;
        let html = serde_json::to_string(&error_html(url)).map_err(|e| e.to_string())?;
        tab.webview
            .eval(format!("document.open();document.write({html});document.close();"))
            .map_err(|e| e.to_string())?;
        tab.url = url.to_string();
        tab.loading = false;
        tab.can_go_back = true;
        let info = tab.to_info(id, self.active == Some(id));
        self.emit_tab(info);
        Ok(())
    }

    fn emit_tabs(&self) {
        let _ = self
            .handle
            .emit_to(CHROME_LABEL, "tabs-changed", self.snapshot());
        let _ = self
            .handle
            .emit_to(CHROME_LABEL, "active-tab-changed", self.active);
    }

    fn emit_tab(&self, info: TabInfo) {
        let _ = self.handle.emit_to(CHROME_LABEL, "tab-updated", info);
    }
}

/// Create a child webview for a reserved tab.
///
/// `Window::add_child` blocks on the main thread, so callers must not hold the
/// `TabsState` lock here: page-load callbacks can fire during creation and
/// return immediately when the tab has not been inserted yet.
pub fn build_tab_webview(context: &TabContext, pending: &PendingTab) -> Result<Webview, String> {
    let page_handle = context.handle.clone();
    let title_handle = context.handle.clone();
    let popup_handle = context.handle.clone();

    let builder = WebviewBuilder::new(
        pending.label.clone(),
        WebviewUrl::External(pending.parsed.clone()),
    )
    .data_directory(context.data_dir.clone())
    .profile_identifier(PROFILE_ID)
    .browser_accelerator_keys(true)
    .on_page_load(move |webview, payload| {
        let url = payload.url().to_string();
        let loading = matches!(payload.event(), PageLoadEvent::Started);
        on_page_load(&page_handle, &webview, url, loading);
    })
    .on_document_title_changed(move |webview, title| {
        on_title_changed(&title_handle, &webview, title);
    })
    .on_new_window(move |url, _features| {
        let _ = popup_handle.emit_to(CHROME_LABEL, "open-tab", url.as_str());
        NewWindowResponse::Deny
    });

    context
        .window
        .add_child(
            builder,
            LogicalPosition::new(0.0, TOOLBAR_HEIGHT),
            LogicalSize::new(1200.0, 700.0),
        )
        .map_err(|e| e.to_string())
}

/// Apply WebView2's native mute flag and read the value back.
///
/// `with_webview` executes the closure on the UI thread, where the COM objects
/// live. The result travels back through a channel because the closure cannot
/// return a value. This must not be called from the UI thread itself.
#[cfg(windows)]
pub fn set_webview_muted(webview: &Webview, muted: bool) -> Result<bool, String> {
    use std::sync::mpsc;
    use std::time::Duration;

    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
    use windows_core::{Interface, BOOL};

    let (tx, rx) = mpsc::channel();
    let target = webview.clone();
    target.with_webview(move |platform| {
        let result: windows_core::Result<bool> = (|| unsafe {
            let core = platform.controller().CoreWebView2()?;
            let core8 = core.cast::<ICoreWebView2_8>()?;
            core8.SetIsMuted(muted)?;
            let mut observed = BOOL(0);
            core8.IsMuted(&mut observed)?;
            Ok(observed.as_bool())
        })();
        let _ = tx.send(result);
    })
    .map_err(|e| e.to_string())?;

    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|e| format!("mute operation timed out: {e}"))?
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub fn set_webview_muted(_webview: &Webview, _muted: bool) -> Result<bool, String> {
    Err("per-tab mute is only available on Windows".to_string())
}

/// What should happen after a tab is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseOutcome {
    /// Activate this surviving tab.
    Activate(TabId),
    /// No tabs remain, so the application should exit.
    Exit,
}

/// Decide the close behaviour without touching any webviews.
pub fn close_outcome(order: &[TabId], active: TabId, closed: TabId) -> CloseOutcome {
    match neighbour_after_close(order, active, closed) {
        Some(id) => CloseOutcome::Activate(id),
        None => CloseOutcome::Exit,
    }
}

/// Pick the tab to activate after `closed` is removed.
pub fn neighbour_after_close(order: &[TabId], active: TabId, closed: TabId) -> Option<TabId> {
    let position = order.iter().position(|&id| id == closed)?;
    let remaining: Vec<TabId> = order.iter().copied().filter(|&id| id != closed).collect();

    if remaining.is_empty() {
        return None;
    }
    if active != closed {
        return Some(active);
    }

    let index = position.min(remaining.len() - 1);
    remaining.get(index).copied().or_else(|| remaining.last().copied())
}

pub fn on_page_load(handle: &AppHandle, webview: &Webview, url: String, loading: bool) {
    let label = webview.label().to_string();
    let info = {
        let Some(state) = handle.try_state::<Mutex<TabsState>>() else {
            return;
        };
        let Ok(mut state) = state.lock() else {
            return;
        };
        let Some(id) = state
            .tabs
            .iter()
            .find(|(_, tab)| tab.label == label)
            .map(|(id, _)| *id)
        else {
            return;
        };
        let active = state.active == Some(id);
        let tab = state
            .tabs
            .get_mut(&id)
            .expect("tab id came from the tab map");
        tab.url = url;
        tab.loading = loading;
        if loading {
            tab.can_go_back = true;
        }
        Some(tab.to_info(id, active))
    };

    if let Some(info) = info {
        let _ = handle.emit_to(CHROME_LABEL, "tab-updated", info);
    }
}

pub fn on_title_changed(handle: &AppHandle, webview: &Webview, title: String) {
    let label = webview.label().to_string();
    let info = {
        let Some(state) = handle.try_state::<Mutex<TabsState>>() else {
            return;
        };
        let Ok(mut state) = state.lock() else {
            return;
        };
        let Some(id) = state
            .tabs
            .iter()
            .find(|(_, tab)| tab.label == label)
            .map(|(id, _)| *id)
        else {
            return;
        };
        let active = state.active == Some(id);
        let tab = state
            .tabs
            .get_mut(&id)
            .expect("tab id came from the tab map");
        tab.title = if title.trim().is_empty() {
            "Twitch".to_string()
        } else {
            title
        };
        Some(tab.to_info(id, active))
    };

    if let Some(info) = info {
        let _ = handle.emit_to(CHROME_LABEL, "tab-updated", info);
    }
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn error_html(url: &str) -> String {
    let escaped = html_escape(url);
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Could not load page</title>
<style>
  body {{ margin: 0; display: grid; place-items: center; height: 100vh;
         background: #202124; color: #e8eaed; font: 14px system-ui, sans-serif; }}
  main {{ text-align: center; max-width: 600px; padding: 24px; }}
  code {{ display: block; margin: 16px 0; word-break: break-all; color: #9aa0a6; }}
  button {{ padding: 8px 18px; border: 0; border-radius: 4px;
           background: #8ab4f8; color: #202124; cursor: pointer; font-weight: 600; }}
</style>
</head>
<body>
<main>
  <h1>Could not load this page</h1>
  <code>{escaped}</code>
  <button onclick="location.reload()">Retry</button>
</main>
</body>
</html>"#
    )
}

#[cfg(test)]
mod tests {
    use super::{close_outcome, neighbour_after_close, CloseOutcome};

    #[test]
    fn closes_active_tab_and_activates_next() {
        let order = vec![1, 2, 3];
        assert_eq!(neighbour_after_close(&order, 2, 2), Some(3));
    }

    #[test]
    fn closing_last_active_tab_activates_previous() {
        let order = vec![1, 2, 3];
        assert_eq!(neighbour_after_close(&order, 3, 3), Some(2));
    }

    #[test]
    fn closing_inactive_tab_keeps_active() {
        let order = vec![1, 2, 3];
        assert_eq!(neighbour_after_close(&order, 1, 3), Some(1));
    }

    #[test]
    fn closing_only_tab_leaves_none() {
        let order = vec![1];
        assert_eq!(neighbour_after_close(&order, 1, 1), None);
    }

    #[test]
    fn closing_only_tab_exits_the_application() {
        let order = vec![1];
        assert_eq!(close_outcome(&order, 1, 1), CloseOutcome::Exit);
    }

    #[test]
    fn closing_active_tab_activates_the_neighbour() {
        let order = vec![1, 2, 3];
        assert_eq!(close_outcome(&order, 2, 2), CloseOutcome::Activate(3));
    }
}
