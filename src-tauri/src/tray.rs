//! System tray / menu bar icon implementation
//!
//! Provides menu bar mode for Turnstile, allowing the app to run
//! as a menu bar app.
//!
//! Note: Tauri v2's tray icon API does not currently support drag-drop
//! file events. This would require native macOS APIs (NSStatusItem's drag-drop
//! delegate) which is not exposed through Tauri. Users should drag files to the
//! main window instead. See: https://github.com/tauri-apps/tauri/issues for
//! potential future support.

use tauri::{
    image::Image,
    menu::{MenuBuilder, MenuItemBuilder},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager,
};

/// Initialize the system tray icon
///
/// Creates a menu bar icon with:
/// - Context menu with Show Window, Pause All, Resume All, Quit options
/// - Left-click to show/focus the main window
pub fn init_tray(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    // Build menu items
    let show_window = MenuItemBuilder::with_id("show_window", "Show Turnstile")
        .build(app)?;
    let separator1 = tauri::menu::PredefinedMenuItem::separator(app)?;
    let pause_all = MenuItemBuilder::with_id("pause_all", "Pause All Transfers")
        .build(app)?;
    let resume_all = MenuItemBuilder::with_id("resume_all", "Resume All Transfers")
        .build(app)?;
    let separator2 = tauri::menu::PredefinedMenuItem::separator(app)?;
    let quit = MenuItemBuilder::with_id("quit", "Quit Turnstile")
        .accelerator("CmdOrCtrl+Q")
        .build(app)?;

    // Build the menu
    let menu = MenuBuilder::new(app)
        .items(&[
            &show_window,
            &separator1,
            &pause_all,
            &resume_all,
            &separator2,
            &quit,
        ])
        .build()?;

    // Load the tray icon image
    // Using 32x32 icon - macOS will scale appropriately for menu bar
    let icon_bytes = include_bytes!("../icons/32x32.png");
    let icon = Image::from_bytes(icon_bytes)?;

    // Build the tray icon
    let _tray = TrayIconBuilder::new()
        .icon_templated(icon) // Template image so macOS adapts it to dark/light mode
        .menu(&menu)
        .show_menu_on_left_click(false) // Left click shows window, right click shows menu
        .tooltip("Turnstile - File Offload")
        .on_menu_event(move |app, event| {
            handle_menu_event(app, event.id.as_ref());
        })
        .on_tray_icon_event(|tray, event| {
            // Handle left-click to show/focus window
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                show_main_window(app);
            }
        })
        .build(app)?;

    tracing::info!("System tray initialized");
    Ok(())
}

/// Handle menu item clicks
fn handle_menu_event(app: &AppHandle, menu_id: &str) {
    match menu_id {
        "show_window" => {
            show_main_window(app);
        }
        "pause_all" => {
            tracing::info!("Pause all transfers requested from tray");
            // Emit event to frontend to pause all jobs
            if let Err(e) = app.emit("tray:pause_all", ()) {
                tracing::error!("Failed to emit pause_all event: {}", e);
            }
        }
        "resume_all" => {
            tracing::info!("Resume all transfers requested from tray");
            // Emit event to frontend to resume all jobs
            if let Err(e) = app.emit("tray:resume_all", ()) {
                tracing::error!("Failed to emit resume_all event: {}", e);
            }
        }
        "quit" => {
            tracing::info!("Quit requested from tray");
            app.exit(0);
        }
        _ => {
            tracing::warn!("Unknown menu item clicked: {}", menu_id);
        }
    }
}

/// Show and focus the main window
fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        tracing::debug!("Main window shown and focused");
    } else {
        tracing::warn!("Main window not found");
    }
}

/// Update app mode (dock vs menu bar)
///
/// When switching to menu bar mode:
/// - Hide dock icon
/// - Show menu bar icon
///
/// When switching to dock mode:
/// - Show dock icon
/// - Optionally hide menu bar icon (or keep both)
#[cfg(target_os = "macos")]
pub fn set_app_mode(app: &AppHandle, mode: &str) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::ActivationPolicy;

    match mode {
        "menu_bar" => {
            // Hide from dock, show only in menu bar
            app.set_activation_policy(ActivationPolicy::Accessory)?;
            tracing::info!("Switched to menu bar mode");
        }
        _ => {
            // "dock" (and anything unknown): show in dock, the normal app behavior
            app.set_activation_policy(ActivationPolicy::Regular)?;
            tracing::info!("Switched to dock mode");
        }
    }

    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn set_app_mode(_app: &AppHandle, _mode: &str) -> Result<(), Box<dyn std::error::Error>> {
    // On non-macOS platforms, this is a no-op
    Ok(())
}
