#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod tabs;
mod urls;

use std::path::PathBuf;
use std::sync::Mutex;

use tauri::{
    webview::WebviewBuilder, AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl,
    WindowEvent,
};

use crate::tabs::TabsState;

const CHROME_LABEL: &str = "chrome";
const TOOLBAR_HEIGHT: f64 = 88.0;

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::list_tabs,
            commands::create_tab,
            commands::close_tab,
            commands::activate_tab,
            commands::navigate,
            commands::reload,
            commands::go_back,
            commands::set_tab_muted,
        ])
        .setup(|app| {
            let window = tauri::Window::builder(app, "main")
                .title("TwitchTube")
                .inner_size(1200.0, 800.0)
                .min_inner_size(640.0, 480.0)
                .visible(false)
                .build()?;

            // Keep the existing WebView profile location when changing the bundle identifier.
            let data_dir = app.path().resolve(
                PathBuf::from("com.twitchtube.app").join("WebView"),
                tauri::path::BaseDirectory::Data,
            )?;
            std::fs::create_dir_all(&data_dir)?;

            app.manage(Mutex::new(TabsState::new(
                app.handle().clone(),
                window.clone(),
                data_dir,
            )));

            let resize_handle = app.handle().clone();
            window.on_window_event(move |event| match event {
                // Focus changes accompany minimize/restore on Windows, so use
                // them to re-run sync_visibility as well as resize/DPI work.
                WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Focused(_) => {
                    relayout_from_handle(&resize_handle);
                }
                _ => {}
            });

            let startup_handle = app.handle().clone();
            let startup_window = window.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = create_startup_webviews(&startup_handle, &startup_window) {
                    eprintln!("TwitchTube startup failed: {error}");
                }
            });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running TwitchTube");
}

fn create_startup_webviews(handle: &AppHandle, window: &tauri::Window) -> Result<(), String> {
    let managed = handle.state::<Mutex<TabsState>>();
    let (context, pending) = {
        let mut state = managed.lock().map_err(|e| e.to_string())?;
        (state.context(), state.prepare_tab(None)?)
    };
    let webview = tabs::build_tab_webview(&context, &pending)?;
    let startup_tab = managed
        .lock()
        .map_err(|e| e.to_string())?
        .insert_tab(pending, webview)?;

    // Added last so the chrome paints above every content webview.
    let chrome = WebviewBuilder::new(CHROME_LABEL, WebviewUrl::App("index.html".into()));
    window
        .add_child(
            chrome,
            LogicalPosition::new(0.0, 0.0),
            LogicalSize::new(1200.0, TOOLBAR_HEIGHT),
        )
        .map_err(|e| e.to_string())?;

    // Keep the host hidden until the initial tab and chrome are both ready so
    // startup never presents a blank window or an untabbed content view.
    window.show().map_err(|e| e.to_string())?;
    managed
        .lock()
        .map_err(|e| e.to_string())?
        .activate_tab(startup_tab.id)?;

    relayout_from_handle(handle);
    Ok(())
}

fn relayout_from_handle(handle: &AppHandle) {
    let state = handle.state::<Mutex<TabsState>>();
    let Ok(mut guard) = state.try_lock() else {
        // A reentrant window event can arrive while we're already laying out.
        // Dropping it avoids a std::sync::Mutex deadlock on the UI thread.
        return;
    };
    if let Err(error) = guard.relayout() {
        eprintln!("relayout failed: {error}");
    }
}
