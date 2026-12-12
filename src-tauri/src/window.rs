use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow};
use tracing::{debug, warn};

use crate::ipc::IslandBounds;

#[cfg(target_os = "windows")]
fn is_alt_key_pressed() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }
    const VK_MENU: i32 = 0x12;
    unsafe { (GetAsyncKeyState(VK_MENU) as u16 & 0x8000) != 0 }
}

#[cfg(not(target_os = "windows"))]
fn is_alt_key_pressed() -> bool {
    false
}

/// Shared dynamic hit-testing region for the Dynamic Island pill.
pub struct WindowHitState {
    pub bounds: Arc<Mutex<IslandBounds>>,
    pub is_ignoring: Arc<Mutex<bool>>,
    pub drawer_locked: Arc<Mutex<bool>>,
    pub click_through_mode: Arc<Mutex<bool>>,
    pub monitor_index: Arc<Mutex<Option<usize>>>,
}

impl Default for WindowHitState {
    fn default() -> Self {
        Self {
            bounds: Arc::new(Mutex::new(IslandBounds::default())),
            is_ignoring: Arc::new(Mutex::new(true)),
            drawer_locked: Arc::new(Mutex::new(false)),
            click_through_mode: Arc::new(Mutex::new(false)),
            monitor_index: Arc::new(Mutex::new(None)),
        }
    }
}

/// Positions the overlay window at the top edge of the chosen (or current) monitor,
/// aligned horizontally to `"left"`, `"center"`, or `"right"` (24px margin on left/right).
pub fn position_window_aligned(
    window: &WebviewWindow,
    align: &str,
    monitor_index: Option<usize>,
) -> Result<(), String> {
    let monitor = if let Some(idx) = monitor_index {
        let monitors = window.available_monitors().map_err(|e| e.to_string())?;
        if !monitors.is_empty() {
            Some(monitors[idx % monitors.len()].clone())
        } else {
            None
        }
    } else {
        None
    }
    .or_else(|| window.current_monitor().ok().flatten())
    .or_else(|| window.primary_monitor().ok().flatten())
    .ok_or_else(|| "No active monitor detected".to_string())?;

    let monitor_pos = monitor.position();
    let monitor_size = monitor.size();
    let window_size = window.outer_size().map_err(|e| e.to_string())?;
    let margin = (24.0 * monitor.scale_factor()).round() as i32;

    let x = match align {
        "left" => monitor_pos.x + margin,
        "right" => monitor_pos.x + monitor_size.width as i32 - window_size.width as i32 - margin,
        _ => monitor_pos.x + ((monitor_size.width as i32 - window_size.width as i32) / 2),
    };
    let y = monitor_pos.y;

    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(|e| e.to_string())?;

    debug!(
        "Positioned Dynamic Island ({}) at ({}, {}) on monitor {:?}",
        align,
        x,
        y,
        monitor.name()
    );
    Ok(())
}

/// Centers the overlay window horizontally at the top edge of the primary (or current) monitor.
pub fn position_top_center(window: &WebviewWindow) -> Result<(), String> {
    position_window_aligned(window, "center", None)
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

            let click_through = state
                .click_through_mode
                .lock()
                .map(|g| *g)
                .unwrap_or(false);

            // Exact pill bounds (2px tolerance) so nearby browser tabs remain clickable
            let pad = 2.0;
            let over_pill = local_x >= (bounds.x - pad)
                && local_x <= (bounds.x + bounds.width + pad)
                && local_y >= (bounds.y - pad)
                && local_y <= (bounds.y + bounds.height + pad);

            // In Click-Through Mode:
            // - Require Alt ONLY to enter/unlock the pill so accidental clicks pass through to tabs behind it.
            // - Once unlocked (`last_inside == true`), KEEP it interactive while the mouse stays over the pill
            //   so the user can release Alt and click buttons freely! Re-locks automatically when mouse leaves.
            let inside = if click_through {
                if last_inside {
                    over_pill
                } else {
                    over_pill && is_alt_key_pressed()
                }
            } else {
                over_pill
            };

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
pub fn set_click_through_mode(
    app: AppHandle,
    state: tauri::State<'_, WindowHitState>,
    enabled: bool,
) -> Result<(), String> {
    if let Ok(mut guard) = state.click_through_mode.lock() {
        *guard = enabled;
    }
    if enabled {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.set_ignore_cursor_events(true);
        }
        if let Ok(mut guard) = state.is_ignoring.lock() {
            *guard = true;
        }
        let _ = app.emit("island_hover_changed", false);
    }
    let _ = app.emit("click_through_changed", enabled);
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

#[tauri::command]
pub fn set_island_alignment(
    app: AppHandle,
    state: tauri::State<'_, WindowHitState>,
    align: String,
    cycle_monitor: bool,
) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;

    let monitor_idx = if cycle_monitor {
        let monitors = window.available_monitors().map_err(|e| e.to_string())?;
        let count = monitors.len().max(1);
        let mut guard = state
            .monitor_index
            .lock()
            .map_err(|_| "Failed to acquire monitor lock".to_string())?;
        let next = match *guard {
            Some(curr) => (curr + 1) % count,
            None => {
                // Start cycling from the monitor after the current one if multiple exist
                let current_name = window
                    .current_monitor()
                    .ok()
                    .flatten()
                    .and_then(|m| m.name().cloned());
                let current_idx = current_name
                    .as_deref()
                    .and_then(|name| {
                        monitors
                            .iter()
                            .position(|m| m.name().map(|n| n.as_str()) == Some(name))
                    })
                    .unwrap_or(0);
                (current_idx + 1) % count
            }
        };
        *guard = Some(next);
        Some(next)
    } else {
        state
            .monitor_index
            .lock()
            .ok()
            .and_then(|guard| *guard)
    };

    position_window_aligned(&window, &align, monitor_idx)
}
