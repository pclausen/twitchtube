use std::sync::Mutex;

use tauri::{AppHandle, State, Webview};

use crate::tabs::{self, TabId, TabInfo, TabsState};

type Tabs<'a> = State<'a, Mutex<TabsState>>;

#[tauri::command]
pub fn list_tabs(state: Tabs<'_>) -> Result<Vec<TabInfo>, String> {
    Ok(state.lock().map_err(|e| e.to_string())?.snapshot())
}

#[tauri::command]
pub async fn create_tab(url: Option<String>, state: Tabs<'_>) -> Result<TabInfo, String> {
    create_tab_inner(url, &state).await
}

async fn create_tab_inner(url: Option<String>, state: &Tabs<'_>) -> Result<TabInfo, String> {
    let (context, pending) = {
        let mut state = state.lock().map_err(|e| e.to_string())?;
        (state.context(), state.prepare_tab(url)?)
    };

    // `add_child` dispatches to the main thread and waits; never hold the state
    // lock across it, or page-load callbacks would deadlock on the same mutex.
    let webview = tabs::build_tab_webview(&context, &pending)?;
    let info = {
        let mut state = state.lock().map_err(|e| e.to_string())?;
        state.insert_tab(pending, webview)?
    };
    // The new child webview was raised above chrome by wry; restore chrome's
    // z-order so its mute and close buttons stay clickable.
    state.lock().map_err(|e| e.to_string())?.raise_chrome()?;
    Ok(info)
}

#[tauri::command]
pub async fn close_tab(id: TabId, state: Tabs<'_>, app: AppHandle) -> Result<(), String> {
    let was_last = state.lock().map_err(|e| e.to_string())?.close_tab(id)?;
    if was_last {
        app.exit(0);
    }
    Ok(())
}

#[tauri::command]
pub fn activate_tab(id: TabId, state: Tabs<'_>) -> Result<(), String> {
    let mut state = state.lock().map_err(|e| e.to_string())?;
    state.activate_tab(id)
}

#[tauri::command]
pub fn navigate(id: TabId, url: String, state: Tabs<'_>) -> Result<(), String> {
    let mut state = state.lock().map_err(|e| e.to_string())?;
    state.navigate(id, &url)
}

#[tauri::command]
pub fn reload(id: TabId, state: Tabs<'_>) -> Result<(), String> {
    let webview = state
        .lock()
        .map_err(|e| e.to_string())?
        .webview_for(id)
        .ok_or_else(|| format!("unknown tab {id}"))?;
    reload_webview(&webview)
}

#[tauri::command]
pub fn go_back(id: TabId, state: Tabs<'_>) -> Result<(), String> {
    let mut state = state.lock().map_err(|e| e.to_string())?;
    state.go_back(id)
}

#[tauri::command]
pub async fn set_tab_muted(id: TabId, muted: bool, state: Tabs<'_>) -> Result<(), String> {
    // Release the state lock before with_webview dispatches to the UI thread:
    // webview callbacks can fire there and would otherwise wait on this mutex.
    let webview = state
        .lock()
        .map_err(|e| e.to_string())?
        .webview_for(id)
        .ok_or_else(|| format!("unknown tab {id}"))?;
    let applied = tabs::set_webview_muted(&webview, muted)?;
    state
        .lock()
        .map_err(|e| e.to_string())?
        .record_muted(id, applied)?;
    Ok(())
}

fn reload_webview(webview: &Webview) -> Result<(), String> {
    webview.reload().map_err(|e| e.to_string())
}
