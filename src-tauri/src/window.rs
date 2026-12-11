use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow};
use tracing::{debug, warn};

use crate::ipc::IslandBounds;

/// Shared dynamic hit-testing region for the Dynamic Island pill.
pub struct WindowHitState {
    pub bounds: Arc<Mutex<IslandBounds>>,
    pub is_ignoring: Arc<Mutex<bool>>,
}

impl Default for WindowHitState {
    fn default() -> Self {
        Self {
            bounds: Arc::new(Mutex::new(IslandBounds::default())),
            is_ignoring: Arc::new(Mutex::new(true)),
        }
    }
}

/// Centers the overlay window horizontally at the top edge of the primary (or current) monitor.
/// Accounts for multi-monitor offsets and DPI scale factors.
pub fn position_top_center(window: &WebviewWindow) -> Result<(), String> {
    let monitor = window
        .current_monitor()
        .map_err(|e| e.to_string())?
        .or_else(|| window.primary_monitor().ok().flatten())
        .ok_or_else(|| "No active monitor detected".to_string())?;

    let monitor_pos = monitor.position();
    let monitor_size = monitor.size();
    let window_size = window.outer_size().map_err(|e| e.to_string())?;

    let x = monitor_pos.x + ((monitor_size.width as i32 - window_size.width as i32) / 2);
    let y = monitor_pos.y;

    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(|e| e.to_string())?;

    debug!(
        "Positioned Dynamic Island at ({}, {}) on monitor {:?}",
        x,
        y,
        monitor.name()
    );
    Ok(())
}

/// Starts a lightweight background cursor watcher that toggles `set_ignore_cursor_events`
/// dynamically based on whether the mouse pointer is inside the active pill bounds.
///
/// Why this is essential on Windows:
/// Once `set_ignore_cursor_events(true)` is enabled, DOM `mouseenter` events cannot fire.
/// Polling cursor position in Rust at 40ms (~25Hz, <0.2% CPU) detects when the cursor enters
/// the pill rectangle and immediately restores pointer interactivity (`false`), then restores
/// click-through (`true`) as soon as the cursor leaves.
pub fn spawn_cursor_hit_tester(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut last_inside = false;
        let mut interval = tokio::time::interval(Duration::from_millis(40));

        loop {
            interval.tick().await;

            let Some(window) = app.get_webview_window("main") else {
                continue;
            };

            let Ok(cursor) = window.cursor_position() else {
                continue;
            };
            let Ok(win_pos) = window.outer_position() else {
                continue;
            };
            let Ok(scale) = window.scale_factor() else {
                continue;
            };

            let state = app.state::<WindowHitState>();
            let bounds = match state.bounds.lock() {
                Ok(guard) => *guard,
                Err(_) => continue,
            };

            // Convert physical cursor coordinates to logical window-local coordinates
            let local_x = (cursor.x - win_pos.x as f64) / scale;
            let local_y = (cursor.y - win_pos.y as f64) / scale;

            // Add a small 6px interactive padding so edge hovers feel effortless
            let pad = 6.0;
            let inside = local_x >= (bounds.x - pad)
                && local_x <= (bounds.x + bounds.width + pad)
                && local_y >= (bounds.y - pad)
                && local_y <= (bounds.y + bounds.height + pad);

            if inside != last_inside {
                last_inside = inside;
                let ignore = !inside;
                if let Err(err) = window.set_ignore_cursor_events(ignore) {
                    warn!("Failed to toggle ignore_cursor_events({}): {}", ignore, err);
                } else if let Ok(mut guard) = state.is_ignoring.lock() {
                    *guard = ignore;
                }
                let _ = app.emit("island_hover_changed", inside);
            }
        }
    });
}

#[tauri::command]
pub fn set_ignore_cursor_events(
    app: AppHandle,
    state: tauri::State<'_, WindowHitState>,
    ignore: bool,
) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;
    window
        .set_ignore_cursor_events(ignore)
        .map_err(|e| e.to_string())?;
    if let Ok(mut guard) = state.is_ignoring.lock() {
        *guard = ignore;
    }
    Ok(())
}

#[tauri::command]
pub fn update_island_bounds(
    state: tauri::State<'_, WindowHitState>,
    bounds: IslandBounds,
) -> Result<(), String> {
    let mut guard = state
        .bounds
        .lock()
        .map_err(|_| "Failed to acquire bounds lock".to_string())?;
    *guard = bounds;
    Ok(())
}

#[tauri::command]
pub fn recenter_island(app: AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;
    position_top_center(&window)
}
