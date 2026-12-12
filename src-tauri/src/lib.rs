mod ipc;
mod lyrics;
mod player;
mod providers;
mod shortcuts;
mod sync;
mod window;

use tauri::{
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager,
};
use tracing::{info, warn};

use crate::ipc::{
    AuthStatus, AutoSyncRule, ImportedPlaylistResult, LocalPlaylist, LyricSearchCandidate,
    MusicSource, PlayerState, PlaylistSummary, QueueState, SearchResults, SoundCloudAudioStream,
    SyncRequest, SyncedLyrics, Track, TrackMapping, UnmatchedTrackItem,
};
use crate::lyrics::LyricsClient;
use crate::player::UnifiedPlayer;
use crate::providers::MusicProvider;
use crate::sync::db::SyncDatabase;
use crate::sync::engine::SyncEngine;
use crate::window::{
    position_top_center, recenter_island, set_click_through_mode, set_drawer_lock,
    set_ignore_cursor_events, set_island_alignment, spawn_cursor_hit_tester, update_island_bounds,
    WindowHitState,
};

#[tauri::command]
async fn get_player_state(player: tauri::State<'_, UnifiedPlayer>) -> Result<PlayerState, String> {
    Ok(player.get_state().await)
}

#[tauri::command]
async fn toggle_play(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
) -> Result<PlayerState, String> {
    player.toggle_play(&app).await
}

#[tauri::command]
async fn next_track(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
) -> Result<PlayerState, String> {
    player.next_track(&app).await
}

#[tauri::command]
async fn prev_track(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
) -> Result<PlayerState, String> {
    player.prev_track(&app).await
}

#[tauri::command]
async fn seek(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
    position_ms: u64,
) -> Result<PlayerState, String> {
    player.seek(&app, position_ms).await
}

#[tauri::command]
async fn set_volume(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
    volume_percent: u8,
) -> Result<PlayerState, String> {
    player.set_volume(&app, volume_percent).await
}

#[tauri::command]
async fn switch_source(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
    source: MusicSource,
) -> Result<PlayerState, String> {
    player.switch_source(&app, source).await
}

#[tauri::command]
async fn play_soundcloud_track(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
    track: Track,
) -> Result<PlayerState, String> {
    player.play_soundcloud_track(&app, track).await
}

#[tauri::command]
async fn fetch_soundcloud_audio(
    player: tauri::State<'_, UnifiedPlayer>,
    track_id: String,
) -> Result<SoundCloudAudioStream, String> {
    player
        .soundcloud
        .fetch_audio_stream(&track_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_cached_soundcloud_audio(
    player: tauri::State<'_, UnifiedPlayer>,
    track_id: String,
) -> Result<Option<String>, String> {
    Ok(player.soundcloud.get_cached_audio_data_url(&track_id))
}

#[tauri::command]
async fn prefetch_soundcloud_next(
    player: tauri::State<'_, UnifiedPlayer>,
    track_id: String,
) -> Result<(), String> {
    let sc = player.soundcloud.clone();
    tokio::spawn(async move {
        sc.prefetch_and_cache(&track_id).await;
    });
    Ok(())
}

#[tauri::command]
async fn step_soundcloud_queue(
    player: tauri::State<'_, UnifiedPlayer>,
    forward: bool,
) -> Result<Option<Track>, String> {
    Ok(player.soundcloud.step_queue(forward).await)
}

#[tauri::command]
async fn set_soundcloud_queue(
    player: tauri::State<'_, UnifiedPlayer>,
    tracks: Vec<Track>,
) -> Result<(), String> {
    player.soundcloud.set_queue(tracks).await;
    Ok(())
}

#[tauri::command]
async fn get_auth_status(player: tauri::State<'_, UnifiedPlayer>) -> Result<AuthStatus, String> {
    Ok(player.get_auth_status().await)
}

#[tauri::command]
async fn start_spotify_auth(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
    client_id: String,
) -> Result<AuthStatus, String> {
    player
        .spotify
        .authenticate_pkce(client_id)
        .await
        .map_err(|e| e.to_string())?;
    let _ = player.refresh_from_active_provider(&app).await;
    Ok(player.get_auth_status().await)
}

#[tauri::command]
async fn save_soundcloud_token(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
    oauth_token: Option<String>,
) -> Result<AuthStatus, String> {
    player
        .soundcloud
        .save_oauth_token(oauth_token)
        .await
        .map_err(|e| e.to_string())?;
    let _ = player.refresh_from_active_provider(&app).await;
    Ok(player.get_auth_status().await)
}

#[tauri::command]
async fn logout_provider(
    player: tauri::State<'_, UnifiedPlayer>,
    source: MusicSource,
) -> Result<AuthStatus, String> {
    match source {
        MusicSource::Spotify => player.spotify.logout().await.map_err(|e| e.to_string())?,
        MusicSource::Soundcloud => player
            .soundcloud
            .logout()
            .await
            .map_err(|e| e.to_string())?,
    }
    Ok(player.get_auth_status().await)
}

#[tauri::command]
async fn get_playlists(
    player: tauri::State<'_, UnifiedPlayer>,
    source: MusicSource,
) -> Result<Vec<PlaylistSummary>, String> {
    match source {
        MusicSource::Spotify => player
            .spotify
            .get_playlists()
            .await
            .map_err(|e| e.to_string()),
        MusicSource::Soundcloud => player
            .soundcloud
            .get_playlists()
            .await
            .map_err(|e| e.to_string()),
    }
}

#[tauri::command]
async fn start_sync(
    engine: tauri::State<'_, SyncEngine>,
    request: SyncRequest,
) -> Result<String, String> {
    engine.enqueue(request).await
}

#[tauri::command]
async fn get_sync_mappings(
    engine: tauri::State<'_, SyncEngine>,
) -> Result<Vec<TrackMapping>, String> {
    engine.db.list_mappings(100)
}

#[tauri::command]
async fn get_lyrics(
    engine: tauri::State<'_, SyncEngine>,
    lyrics: tauri::State<'_, LyricsClient>,
    player: tauri::State<'_, UnifiedPlayer>,
    track_id: Option<String>,
    title: String,
    artist: String,
    duration_ms: u64,
) -> Result<SyncedLyrics, String> {
    let result = lyrics
        .fetch_lyrics(&engine.db, track_id.as_deref(), &title, &artist, duration_ms)
        .await?;

    // Tier 1 Automatic Groq Whisper fallback:
    // If strict Tier 2 LRCLIB+NetEase found no high-confidence synced lyrics AND Groq API key is set,
    // download the actual SoundCloud audio and transcribe exact timestamps with Whisper Large-v3-Turbo!
    if !result.synced && LyricsClient::has_groq_api_key() {
        if let Some(tid) = track_id.as_deref().filter(|s| !s.trim().is_empty()) {
            if let Ok((bytes, filename, mime)) = player.soundcloud.download_audio_bytes(tid).await {
                if let Ok(whisper_res) = lyrics
                    .transcribe_audio_with_groq(
                        &engine.db,
                        tid,
                        Some(&title),
                        Some(&artist),
                        bytes,
                        filename,
                        mime,
                    )
                    .await
                {
                    if whisper_res.synced || whisper_res.plain_lyrics.is_some() {
                        return Ok(whisper_res);
                    }
                }
            }
        }
    }

    Ok(result)
}

#[tauri::command]
async fn transcribe_lyrics_whisper(
    engine: tauri::State<'_, SyncEngine>,
    lyrics: tauri::State<'_, LyricsClient>,
    player: tauri::State<'_, UnifiedPlayer>,
    track_id: String,
) -> Result<SyncedLyrics, String> {
    let state = player.get_state().await;
    let title = state.track.as_ref().map(|t| t.title.clone());
    let artist = state.track.as_ref().map(|t| t.artist.clone());
    let (bytes, filename, mime) = player
        .soundcloud
        .download_audio_bytes(&track_id)
        .await
        .map_err(|e| format!("Không tải được audio SoundCloud: {}", e))?;
    lyrics
        .transcribe_audio_with_groq(
            &engine.db,
            &track_id,
            title.as_deref(),
            artist.as_deref(),
            bytes,
            filename,
            mime,
        )
        .await
}

#[tauri::command]
async fn save_groq_api_key(api_key: Option<String>) -> Result<bool, String> {
    LyricsClient::save_groq_api_key(api_key)
}

#[tauri::command]
async fn has_groq_api_key() -> Result<bool, String> {
    Ok(LyricsClient::has_groq_api_key())
}

#[tauri::command]
async fn search_lyrics_manual(
    lyrics: tauri::State<'_, LyricsClient>,
    query: String,
) -> Result<Vec<LyricSearchCandidate>, String> {
    lyrics.search_lyrics_manual(&query).await
}

#[tauri::command]
async fn save_custom_lyrics(
    engine: tauri::State<'_, SyncEngine>,
    track_id: String,
    lyrics: SyncedLyrics,
    offset_ms: i64,
) -> Result<(), String> {
    engine.db.save_custom_lyrics(&track_id, &lyrics, offset_ms)
}

#[tauri::command]
async fn save_lyric_offset(
    engine: tauri::State<'_, SyncEngine>,
    track_id: String,
    offset_ms: i64,
) -> Result<(), String> {
    engine.db.save_lyric_offset(&track_id, offset_ms)
}

#[tauri::command]
async fn get_related_soundcloud_tracks(
    player: tauri::State<'_, UnifiedPlayer>,
    track_id: String,
) -> Result<Vec<Track>, String> {
    player
        .soundcloud
        .get_related_tracks(&track_id, 8)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn record_play_history(
    engine: tauri::State<'_, SyncEngine>,
    track: Track,
) -> Result<(), String> {
    engine.db.record_play_history(&track)
}

#[tauri::command]
async fn get_play_history(
    engine: tauri::State<'_, SyncEngine>,
    limit: usize,
) -> Result<Vec<Track>, String> {
    engine.db.list_play_history(limit)
}

#[tauri::command]
async fn resolve_soundcloud_url(
    player: tauri::State<'_, UnifiedPlayer>,
    url: String,
) -> Result<Track, String> {
    player
        .soundcloud
        .resolve_track_url(&url)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn import_playlist_from_url(
    player: tauri::State<'_, UnifiedPlayer>,
    engine: tauri::State<'_, SyncEngine>,
    url: String,
) -> Result<ImportedPlaylistResult, String> {
    let (name, tracks) = player
        .soundcloud
        .import_playlist_from_url(&url)
        .await
        .map_err(|e| e.to_string())?;
    let playlist = engine
        .db
        .save_local_playlist(&name, Some(url.trim()), &tracks)?;
    Ok(ImportedPlaylistResult { playlist, tracks })
}

#[tauri::command]
async fn import_soundcloud_daily_drops(
    player: tauri::State<'_, UnifiedPlayer>,
    engine: tauri::State<'_, SyncEngine>,
) -> Result<ImportedPlaylistResult, String> {
    let (name, tracks) = player
        .soundcloud
        .fetch_daily_drops()
        .await
        .map_err(|e| e.to_string())?;
    let playlist = engine
        .db
        .save_local_playlist(&name, Some("https://soundcloud.com/discover"), &tracks)?;
    Ok(ImportedPlaylistResult { playlist, tracks })
}

#[tauri::command]
async fn list_local_playlists(
    engine: tauri::State<'_, SyncEngine>,
) -> Result<Vec<LocalPlaylist>, String> {
    engine.db.list_local_playlists()
}

#[tauri::command]
async fn get_local_playlist_tracks(
    engine: tauri::State<'_, SyncEngine>,
    playlist_id: String,
) -> Result<Vec<Track>, String> {
    engine.db.get_local_playlist_tracks(&playlist_id)
}

#[tauri::command]
async fn delete_local_playlist(
    engine: tauri::State<'_, SyncEngine>,
    playlist_id: String,
) -> Result<Vec<LocalPlaylist>, String> {
    engine.db.delete_local_playlist(&playlist_id)?;
    engine.db.list_local_playlists()
}

#[tauri::command]
async fn toggle_local_like(
    engine: tauri::State<'_, SyncEngine>,
    track: Track,
) -> Result<bool, String> {
    engine.db.toggle_liked_track(&track)
}

#[tauri::command]
async fn is_track_liked(
    engine: tauri::State<'_, SyncEngine>,
    track_id: String,
) -> Result<bool, String> {
    engine.db.is_track_liked(&track_id)
}

#[tauri::command]
async fn search_all(
    player: tauri::State<'_, UnifiedPlayer>,
    query: String,
) -> Result<SearchResults, String> {
    player.search_all(&query).await
}

#[tauri::command]
async fn play_track(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
    track: Track,
) -> Result<PlayerState, String> {
    player.play_track(&app, track).await
}

#[tauri::command]
async fn toggle_like(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
) -> Result<PlayerState, String> {
    player.toggle_like(&app).await
}

#[tauri::command]
async fn get_queue(player: tauri::State<'_, UnifiedPlayer>) -> Result<QueueState, String> {
    player.get_queue().await
}

#[tauri::command]
async fn smart_fallback_switch(
    app: AppHandle,
    player: tauri::State<'_, UnifiedPlayer>,
) -> Result<PlayerState, String> {
    player.smart_fallback_switch(&app).await
}

#[tauri::command]
async fn get_unmatched_tracks(
    engine: tauri::State<'_, SyncEngine>,
) -> Result<Vec<UnmatchedTrackItem>, String> {
    Ok(engine.get_unmatched().await)
}

#[tauri::command]
async fn resolve_manual_match(
    engine: tauri::State<'_, SyncEngine>,
    item_id: String,
    chosen_track: Track,
) -> Result<Vec<UnmatchedTrackItem>, String> {
    engine.resolve_manual_match(&item_id, chosen_track).await
}

#[tauri::command]
async fn list_auto_sync_rules(
    engine: tauri::State<'_, SyncEngine>,
) -> Result<Vec<AutoSyncRule>, String> {
    engine.list_auto_sync_rules()
}

#[tauri::command]
async fn save_auto_sync_rule(
    engine: tauri::State<'_, SyncEngine>,
    rule: AutoSyncRule,
) -> Result<Vec<AutoSyncRule>, String> {
    engine.save_auto_sync_rule(rule)
}

#[tauri::command]
async fn delete_auto_sync_rule(
    engine: tauri::State<'_, SyncEngine>,
    id: String,
) -> Result<Vec<AutoSyncRule>, String> {
    engine.delete_auto_sync_rule(&id)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "dynamic_island_music=info".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_shell::init())
        .manage(WindowHitState::default())
        .setup(|app| {
            let handle = app.handle().clone();

            // Initialize Unified Player & Sync Engine
            let unified_player = UnifiedPlayer::new();
            let sync_db = SyncDatabase::open_default()
                .expect("Failed to open SQLite sync database");
            let sync_engine = SyncEngine::start(
                handle.clone(),
                unified_player.spotify.clone(),
                unified_player.soundcloud.clone(),
                sync_db,
            );

            app.manage(unified_player);
            app.manage(sync_engine);
            app.manage(LyricsClient::new());

            // Configure Dynamic Island overlay window
            if let Some(window) = app.get_webview_window("main") {
                let _ = position_top_center(&window);
                let _ = window.set_ignore_cursor_events(true);
            }

            // Configure Windows System Tray icon & menu
            match MenuBuilder::new(app)
                .text("toggle_island", "Show / Hide Island")
                .text("toggle_click_through", "Click-Through Tabs (Hold Alt)")
                .text("recenter", "Recenter Top-Center")
                .separator()
                .text("quit", "Quit")
                .build()
            {
                Ok(tray_menu) => {
                    let mut tray_builder = TrayIconBuilder::new()
                        .menu(&tray_menu)
                        .tooltip("Dynamic Island Music")
                        .on_menu_event(|app, event| match event.id().as_ref() {
                            "toggle_island" => {
                                if let Some(window) = app.get_webview_window("main") {
                                    if window.is_visible().unwrap_or(true) {
                                        let _ = window.hide();
                                    } else {
                                        let _ = window.show();
                                        let _ = position_top_center(&window);
                                    }
                                }
                            }
                            "toggle_click_through" => {
                                let hit = app.state::<WindowHitState>();
                                let next = hit
                                    .click_through_mode
                                    .lock()
                                    .map(|mut g| {
                                        *g = !*g;
                                        *g
                                    })
                                    .unwrap_or(false);
                                if next {
                                    if let Some(window) = app.get_webview_window("main") {
                                        let _ = window.set_ignore_cursor_events(true);
                                    }
                                    let _ = app.emit("island_hover_changed", false);
                                }
                                let _ = app.emit("click_through_changed", next);
                            }
                            "recenter" => {
                                if let Some(window) = app.get_webview_window("main") {
                                    let _ = window.show();
                                    let _ = position_top_center(&window);
                                }
                            }
                            "quit" => {
                                app.exit(0);
                            }
                            _ => {}
                        })
                        .on_tray_icon_event(|tray, event| {
                            if let TrayIconEvent::Click {
                                button: MouseButton::Left,
                                button_state: MouseButtonState::Up,
                                ..
                            } = event
                            {
                                let app = tray.app_handle();
                                if let Some(window) = app.get_webview_window("main") {
                                    if window.is_visible().unwrap_or(true) {
                                        let _ = window.hide();
                                    } else {
                                        let _ = window.show();
                                        let _ = position_top_center(&window);
                                    }
                                }
                            }
                        });

                    if let Some(icon) = app.default_window_icon() {
                        tray_builder = tray_builder.icon(icon.clone());
                    }

                    if let Err(err) = tray_builder.build(app) {
                        warn!("Failed to initialize system tray icon: {}", err);
                    }
                }
                Err(err) => {
                    warn!("Failed to build system tray menu: {}", err);
                }
            }

            // Start dynamic cursor hit-tester, background player poller, and media shortcuts
            spawn_cursor_hit_tester(handle.clone());
            UnifiedPlayer::spawn_background_poller(handle.clone());
            shortcuts::register_media_shortcuts(&handle);

            // Auto-connect SoundCloud public client_id on startup so Search & Play work immediately
            let sc_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let player = sc_handle.state::<UnifiedPlayer>();
                if player.soundcloud.ensure_client_id(false).await.is_ok() {
                    let state = player.get_state().await;
                    let _ = sc_handle.emit("player_state_changed", &state);
                }
            });

            info!("Dynamic Island Music initialized");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            set_ignore_cursor_events,
            set_click_through_mode,
            set_drawer_lock,
            update_island_bounds,
            recenter_island,
            set_island_alignment,
            get_player_state,
            toggle_play,
            next_track,
            prev_track,
            seek,
            set_volume,
            switch_source,
            play_soundcloud_track,
            fetch_soundcloud_audio,
            get_cached_soundcloud_audio,
            prefetch_soundcloud_next,
            step_soundcloud_queue,
            set_soundcloud_queue,
            get_auth_status,
            start_spotify_auth,
            save_soundcloud_token,
            logout_provider,
            get_playlists,
            start_sync,
            get_sync_mappings,
            get_lyrics,
            transcribe_lyrics_whisper,
            save_groq_api_key,
            has_groq_api_key,
            search_lyrics_manual,
            save_custom_lyrics,
            save_lyric_offset,
            get_related_soundcloud_tracks,
            record_play_history,
            get_play_history,
            resolve_soundcloud_url,
            import_playlist_from_url,
            import_soundcloud_daily_drops,
            list_local_playlists,
            get_local_playlist_tracks,
            delete_local_playlist,
            toggle_local_like,
            is_track_liked,
            search_all,
            play_track,
            toggle_like,
            get_queue,
            smart_fallback_switch,
            get_unmatched_tracks,
            resolve_manual_match,
            list_auto_sync_rules,
            save_auto_sync_rule,
            delete_auto_sync_rule,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Dynamic Island Music");
}
