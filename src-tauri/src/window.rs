use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow};
use tracing::{debug, warn};

use crate::ipc::IslandBounds;

/// Shared dynamic hit-testing region for the Dynamic Island pill.
pub struct WindowHitState {
    pub bounds: Arc<Mutex<IslandBounds>>,
    pub is_ignoring: Arc<Mutex<bool>>,
    pub drawer_locked: Arc<Mutex<bool>>,
}

impl Default for WindowHitState {
    fn default() -> Self {
        Self {
            bounds: Arc::new(Mutex::new(IslandBounds::default())),
            is_ignoring: Arc::new(Mutex::new(true)),
            drawer_locked: Arc::new(Mutex::new(false)),
        }
    }
}

/// Centers the overlay window horizontally at the top edge of the primary (or current) monitor.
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

/// Lightweight cursor hit-tester that toggles `set_ignore_cursor_events` cleanly:
/// - When `drawer_locked` is true (Search/Lyrics/Sync/Auth drawer open), keeps cursor
///   interactivity enabled so typing and `<select>` dropdowns never lose focus or flicker.
/// - Adds a 160ms leave grace period (4 ticks) so grazing the pill edge never flickers.
pub fn spawn_cursor_hit_tester(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut last_inside = false;
        let mut outside_ticks: u8 = 0;
        let mut interval = tokio::time::interval(Duration::from_millis(40));

        loop {
            interval.tick().await;

            let Some(window) = app.get_webview_window("main") else {
                continue;
            };

            let state = app.state::<WindowHitState>();
            let locked = state.drawer_locked.lock().map(|g| *g).unwrap_or(false);
            if locked {
                outside_ticks = 0;
                if !last_inside {
                    last_inside = true;
                    let _ = window.set_ignore_cursor_events(false);
                    if let Ok(mut g) = state.is_ignoring.lock() {
                        *g = false;
                    }
                }
                continue;
            }

            let Ok(cursor) = window.cursor_position() else {
                continue;
            };
            let Ok(win_pos) = window.outer_position() else {
                continue;
            };
            let Ok(scale) = window.scale_factor() else {
                continue;
            };

            let bounds = match state.bounds.lock() {
                Ok(guard) => *guard,
                Err(_) => continue,
            };

            let local_x = (cursor.x - win_pos.x as f64) / scale;
            let local_y = (cursor.y - win_pos.y as f64) / scale;

            let pad = 10.0;
            let inside = local_x >= (bounds.x - pad)
                && local_x <= (bounds.x + bounds.width + pad)
                && local_y >= (bounds.y - pad)
                && local_y <= (bounds.y + bounds.height + pad);

            if inside {
                outside_ticks = 0;
                if !last_inside {
                    last_inside = true;
                    if let Err(err) = window.set_ignore_cursor_events(false) {
                        warn!("Failed to enable cursor events: {}", err);
                    } else if let Ok(mut guard) = state.is_ignoring.lock() {
                        *guard = false;
                    }
                    let _ = app.emit("island_hover_changed", true);
                }
            } else if last_inside {
                outside_ticks = outside_ticks.saturating_add(1);
                if outside_ticks >= 4 {
                    last_inside = false;
                    outside_ticks = 0;
                    if let Err(err) = window.set_ignore_cursor_events(true) {
                        warn!("Failed to restore click-through: {}", err);
                    } else if let Ok(mut guard) = state.is_ignoring.lock() {
                        *guard = true;
                    }
                    let _ = app.emit("island_hover_changed", false);
                }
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
pub fn set_drawer_lock(
    app: AppHandle,
    state: tauri::State<'_, WindowHitState>,
    locked: bool,
) -> Result<(), String> {
    if let Ok(mut guard) = state.drawer_locked.lock() {
        *guard = locked;
    }
    if locked {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.set_ignore_cursor_events(false);
            let _ = window.set_focus();
        }
        if let Ok(mut guard) = state.is_ignoring.lock() {
            *guard = false;
        }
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
