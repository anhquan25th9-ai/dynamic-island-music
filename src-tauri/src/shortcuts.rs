use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tracing::{info, warn};

use crate::ipc::MusicSource;
use crate::player::UnifiedPlayer;
use crate::window::WindowHitState;

/// Registers hardware media keys (Play/Pause, Next, Previous) globally so the
/// Dynamic Island can control playback regardless of which window has focus.
pub fn register_media_shortcuts(app: &AppHandle) {
    let play_pause = Shortcut::new(None, Code::MediaPlayPause);
    let next = Shortcut::new(None, Code::MediaTrackNext);
    let prev = Shortcut::new(None, Code::MediaTrackPrevious);

    let shortcuts = [play_pause, next, prev];

    for shortcut in shortcuts {
        let app_handle = app.clone();
        if let Err(err) = app.global_shortcut().on_shortcut(shortcut, move |_app, s, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            let handle = app_handle.clone();
            let key = s.key;
            tauri::async_runtime::spawn(async move {
                let player = handle.state::<UnifiedPlayer>();
                let source = player.state.lock().await.active_source;

                if source == MusicSource::Soundcloud {
                    let action = match key {
                        Code::MediaPlayPause => "play_pause",
                        Code::MediaTrackNext => "next",
                        Code::MediaTrackPrevious => "prev",
                        _ => return,
                    };
                    let _ = handle.emit("media_key_pressed", action);
                    return;
                }

                let result = match key {
                    Code::MediaPlayPause => player.toggle_play(&handle).await,
                    Code::MediaTrackNext => player.next_track(&handle).await,
                    Code::MediaTrackPrevious => player.prev_track(&handle).await,
                    _ => return,
                };
                if let Err(e) = result {
                    warn!("Global media shortcut {:?} failed: {}", key, e);
                }
            });
        }) {
            warn!("Could not register media shortcut {:?}: {}", shortcut, err);
        } else {
            info!("Registered global media shortcut: {:?}", shortcut);
        }
    }

    // Global shortcut Ctrl+Shift+G to toggle Click-Through Mode anytime from any app
    let toggle_ct = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyG);
    let ct_handle = app.clone();
    if let Err(err) = app.global_shortcut().on_shortcut(toggle_ct, move |_app, _s, event| {
        if event.state != ShortcutState::Pressed {
            return;
        }
        let hit = ct_handle.state::<WindowHitState>();
        let next = hit
            .click_through_mode
            .lock()
            .map(|mut g| {
                *g = !*g;
                *g
            })
            .unwrap_or(false);
        if let Some(window) = ct_handle.get_webview_window("main") {
            let _ = window.set_ignore_cursor_events(next);
        }
        if let Ok(mut g) = hit.is_ignoring.lock() {
            *g = next;
        }
        if next {
            let _ = ct_handle.emit("island_hover_changed", false);
        }
        let _ = ct_handle.emit("click_through_changed", next);
        info!("Toggled click-through mode via Ctrl+Shift+G: {}", next);
    }) {
        warn!("Could not register Ctrl+Shift+G shortcut: {}", err);
    } else {
        info!("Registered global click-through shortcut: Ctrl+Shift+G");
    }
}
