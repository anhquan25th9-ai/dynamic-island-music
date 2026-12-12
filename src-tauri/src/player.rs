use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Mutex;
use tracing::debug;

use crate::ipc::{AuthStatus, MusicSource, PlayerState, QueueState, SearchResults, Track};
use crate::providers::soundcloud::SoundCloudProvider;
use crate::providers::spotify::SpotifyProvider;
use crate::providers::{MusicProvider, ProviderError};
use crate::sync::matcher::{find_best_match, normalize_title};

#[cfg(target_os = "windows")]
fn send_system_media_key(vk: u8) {
    #[link(name = "user32")]
    extern "system" {
        fn keybd_event(b_vk: u8, b_scan: u8, dw_flags: u32, dw_extra_info: usize);
    }
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    unsafe {
        keybd_event(vk, 0, 0, 0);
        keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
    }
}

#[cfg(not(target_os = "windows"))]
fn send_system_media_key(_vk: u8) {}

const VK_MEDIA_NEXT_TRACK: u8 = 0xB0;
const VK_MEDIA_PREV_TRACK: u8 = 0xB1;
const VK_MEDIA_PLAY_PAUSE: u8 = 0xB3;

fn is_spotify_free_or_no_device(err: &ProviderError) -> bool {
    matches!(
        err,
        ProviderError::Api { status: 403, .. }
            | ProviderError::NoActiveDevice
            | ProviderError::NotAuthenticated(_)
    )
}

pub struct UnifiedPlayer {
    pub state: Arc<Mutex<PlayerState>>,
    pub spotify: Arc<SpotifyProvider>,
    pub soundcloud: Arc<SoundCloudProvider>,
}

impl UnifiedPlayer {
    pub fn new() -> Self {
        let spotify = Arc::new(SpotifyProvider::new());
        let soundcloud = Arc::new(SoundCloudProvider::new());

        Self {
            state: Arc::new(Mutex::new(PlayerState::default())),
            spotify,
            soundcloud,
        }
    }

    pub async fn get_state(&self) -> PlayerState {
        let spotify_connected = self.spotify.is_authenticated().await;
        let soundcloud_connected = self.soundcloud.is_authenticated().await;
        let mut guard = self.state.lock().await;
        guard.spotify_connected = spotify_connected;
        guard.soundcloud_connected = soundcloud_connected;
        guard.clone()
    }

    pub async fn get_auth_status(&self) -> AuthStatus {
        AuthStatus {
            spotify_connected: self.spotify.is_authenticated().await,
            soundcloud_connected: self.soundcloud.is_authenticated().await,
            spotify_client_id_configured: self.spotify.has_client_id().await,
        }
    }

    fn provider_for(&self, source: MusicSource) -> Arc<dyn MusicProvider> {
        match source {
            MusicSource::Spotify => self.spotify.clone(),
            MusicSource::Soundcloud => self.soundcloud.clone(),
        }
    }

    async fn emit_state(&self, app: &AppHandle) -> PlayerState {
        let snapshot = self.get_state().await;
        let _ = app.emit("player_state_changed", &snapshot);
        snapshot
    }

    pub async fn refresh_from_active_provider(&self, app: &AppHandle) -> Result<PlayerState, String> {
        let active_source = self.state.lock().await.active_source;
        // SoundCloud playback state is owned natively by the WebView2 MSE audio element
        if active_source == MusicSource::Soundcloud {
            return Ok(self.get_state().await);
        }
        let provider = self.provider_for(active_source);

        if !provider.is_authenticated().await {
            return Ok(self.get_state().await);
        }

        match provider.get_playback_state().await {
            Ok(Some(snap)) => {
                let mut guard = self.state.lock().await;
                let changed = guard.is_playing != snap.is_playing
                    || guard.track != snap.track
                    || guard.volume_percent != snap.volume_percent
                    || guard.progress_ms.abs_diff(snap.progress_ms) >= 900;

                guard.is_playing = snap.is_playing;
                guard.track = snap.track;
                guard.progress_ms = snap.progress_ms;
                guard.volume_percent = snap.volume_percent;
                guard.error = None;
                let result = guard.clone();
                drop(guard);

                if changed {
                    let _ = app.emit("player_state_changed", &result);
                }
                Ok(result)
            }
            Ok(None) => {
                let mut guard = self.state.lock().await;
                guard.is_playing = false;
                guard.error = None;
                Ok(guard.clone())
            }
            Err(err) => {
                debug!("Active provider poll notice: {}", err);
                let mut guard = self.state.lock().await;
                guard.error = Some(err.to_string());
                Ok(guard.clone())
            }
        }
    }

    pub async fn toggle_play(&self, app: &AppHandle) -> Result<PlayerState, String> {
        let active_source = self.state.lock().await.active_source;
        let provider = self.provider_for(active_source);
        match provider.toggle_play().await {
            Ok(new_playing) => {
                let mut guard = self.state.lock().await;
                guard.is_playing = new_playing;
                guard.error = None;
            }
            Err(err) if active_source == MusicSource::Spotify && is_spotify_free_or_no_device(&err) => {
                // Seamless Spotify Free fallback: trigger OS hardware media Play/Pause key
                send_system_media_key(VK_MEDIA_PLAY_PAUSE);
                let mut guard = self.state.lock().await;
                guard.is_playing = !guard.is_playing;
                guard.error = None;
            }
            Err(err) => return Err(err.to_string()),
        }
        Ok(self.emit_state(app).await)
    }

    pub async fn next_track(&self, app: &AppHandle) -> Result<PlayerState, String> {
        let active_source = self.state.lock().await.active_source;
        let provider = self.provider_for(active_source);
        match provider.next_track().await {
            Ok(()) => {}
            Err(err) if active_source == MusicSource::Spotify && is_spotify_free_or_no_device(&err) => {
                send_system_media_key(VK_MEDIA_NEXT_TRACK);
            }
            Err(err) => return Err(err.to_string()),
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        self.refresh_from_active_provider(app).await
    }

    pub async fn prev_track(&self, app: &AppHandle) -> Result<PlayerState, String> {
        let active_source = self.state.lock().await.active_source;
        let provider = self.provider_for(active_source);
        match provider.prev_track().await {
            Ok(()) => {}
            Err(err) if active_source == MusicSource::Spotify && is_spotify_free_or_no_device(&err) => {
                send_system_media_key(VK_MEDIA_PREV_TRACK);
            }
            Err(err) => return Err(err.to_string()),
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        self.refresh_from_active_provider(app).await
    }

    pub async fn seek(&self, app: &AppHandle, position_ms: u64) -> Result<PlayerState, String> {
        let active_source = self.state.lock().await.active_source;
        let provider = self.provider_for(active_source);
        provider.seek(position_ms).await.map_err(|e| e.to_string())?;
        {
            let mut guard = self.state.lock().await;
            guard.progress_ms = position_ms;
        }
        Ok(self.emit_state(app).await)
    }

    pub async fn set_volume(&self, app: &AppHandle, volume_percent: u8) -> Result<PlayerState, String> {
        let active_source = self.state.lock().await.active_source;
        let provider = self.provider_for(active_source);
        provider
            .set_volume(volume_percent)
            .await
            .map_err(|e| e.to_string())?;
        {
            let mut guard = self.state.lock().await;
            guard.volume_percent = volume_percent.min(100);
        }
        Ok(self.emit_state(app).await)
    }

    pub async fn switch_source(&self, app: &AppHandle, source: MusicSource) -> Result<PlayerState, String> {
        {
            let mut guard = self.state.lock().await;
            guard.active_source = source;
            guard.error = None;
        }
        let _ = self.refresh_from_active_provider(app).await;
        Ok(self.emit_state(app).await)
    }

    pub async fn play_soundcloud_track(&self, app: &AppHandle, track: Track) -> Result<PlayerState, String> {
        self.soundcloud.record_track_in_queue(track.clone()).await;
        {
            let mut guard = self.state.lock().await;
            guard.active_source = MusicSource::Soundcloud;
            guard.track = Some(track);
            guard.progress_ms = 0;
            guard.is_playing = true;
            guard.error = None;
        }
        Ok(self.emit_state(app).await)
    }

    pub async fn play_track(&self, app: &AppHandle, track: Track) -> Result<PlayerState, String> {
        match track.source {
            MusicSource::Soundcloud => self.play_soundcloud_track(app, track).await,
            MusicSource::Spotify => {
                match self.spotify.play_track_id(&track.id).await {
                    Ok(()) => {
                        {
                            let mut guard = self.state.lock().await;
                            guard.active_source = MusicSource::Spotify;
                            guard.track = Some(track);
                            guard.progress_ms = 0;
                            guard.is_playing = true;
                            guard.error = None;
                        }
                        Ok(self.emit_state(app).await)
                    }
                    Err(err) if is_spotify_free_or_no_device(&err) => {
                        // Spotify Free / unauthenticated cannot start playback via Spotify Connect:
                        // automatically find and play a full-length matching track on SoundCloud!
                        let query = format!("{} {}", normalize_title(&track.title), track.artist);
                        let candidates = self
                            .soundcloud
                            .search_tracks(&query, 12)
                            .await
                            .map_err(|e| format!("SoundCloud fallback failed: {}", e))?;
                        let full_candidates: Vec<Track> = candidates
                            .iter()
                            .filter(|t| t.duration_ms > 45_000)
                            .cloned()
                            .collect();
                        let pool = if full_candidates.is_empty() {
                            candidates
                        } else {
                            full_candidates
                        };
                        let matched = find_best_match(&track, &pool)
                            .map(|m| m.track.clone())
                            .or_else(|| pool.into_iter().next())
                            .ok_or_else(|| {
                                "No full-length SoundCloud match found for this Spotify track"
                                    .to_string()
                            })?;
                        self.play_soundcloud_track(app, matched).await
                    }
                    Err(err) => Err(err.to_string()),
                }
            }
        }
    }

    pub async fn search_all(&self, query: &str) -> Result<SearchResults, String> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(SearchResults {
                spotify: Vec::new(),
                soundcloud: Vec::new(),
            });
        }
        let (sp_res, sc_res) = tokio::join!(
            self.spotify.search_tracks(q, 6),
            self.soundcloud.search_tracks(q, 6)
        );
        Ok(SearchResults {
            spotify: sp_res.unwrap_or_default(),
            soundcloud: sc_res.unwrap_or_default(),
        })
    }

    pub async fn toggle_like(&self, app: &AppHandle) -> Result<PlayerState, String> {
        let (active_source, track_id, currently_liked) = {
            let guard = self.state.lock().await;
            let Some(track) = guard.track.as_ref() else {
                return Err("No active track to like".to_string());
            };
            (guard.active_source, track.id.clone(), guard.is_liked)
        };
        let provider = self.provider_for(active_source);
        let new_liked = provider
            .toggle_like(&track_id, currently_liked)
            .await
            .map_err(|e| e.to_string())?;
        {
            let mut guard = self.state.lock().await;
            guard.is_liked = new_liked;
        }
        Ok(self.emit_state(app).await)
    }

    pub async fn get_queue(&self) -> Result<QueueState, String> {
        let (active_source, current) = {
            let guard = self.state.lock().await;
            (guard.active_source, guard.track.clone())
        };
        let provider = self.provider_for(active_source);
        let up_next = provider.get_queue().await.unwrap_or_default();
        Ok(QueueState { current, up_next })
    }

    /// Smart Fallback: searches the opposite platform for the currently playing track
    /// using the fuzzy/ISRC matcher and immediately switches playback to it.
    pub async fn smart_fallback_switch(&self, app: &AppHandle) -> Result<PlayerState, String> {
        let (active_source, track) = {
            let guard = self.state.lock().await;
            let Some(t) = guard.track.clone() else {
                return Err("No active track to cross-switch".to_string());
            };
            (guard.active_source, t)
        };

        let target_provider: Arc<dyn MusicProvider> = match active_source {
            MusicSource::Spotify => self.soundcloud.clone(),
            MusicSource::Soundcloud => self.spotify.clone(),
        };

        let query = format!("{} {}", normalize_title(&track.title), track.artist);
        let candidates = target_provider
            .search_tracks(&query, 12)
            .await
            .map_err(|e| format!("Fallback search failed: {}", e))?;

        let pool = if active_source == MusicSource::Spotify {
            let full: Vec<Track> = candidates
                .iter()
                .filter(|t| t.duration_ms > 45_000)
                .cloned()
                .collect();
            if full.is_empty() {
                candidates
            } else {
                full
            }
        } else {
            candidates
        };

        let matched = find_best_match(&track, &pool)
            .map(|m| m.track.clone())
            .or_else(|| pool.into_iter().next())
            .ok_or_else(|| "No matching track found on the other platform".to_string())?;

        self.play_track(app, matched).await
    }

    /// Background adaptive poller: keeps idle CPU < 1% by backing off to 4s when idle
    /// and polling at 2s for Spotify Connect or 500ms (in-memory atomic) for local SoundCloud.
    pub fn spawn_background_poller(app: AppHandle) {
        tauri::async_runtime::spawn(async move {
            loop {
                let player = app.state::<UnifiedPlayer>();
                let (source, is_playing) = {
                    let guard = player.state.lock().await;
                    (guard.active_source, guard.is_playing)
                };

                let _ = player.refresh_from_active_provider(&app).await;

                let sleep_ms = match (source, is_playing) {
                    (MusicSource::Soundcloud, true) => 500,
                    (MusicSource::Spotify, true) => 2000,
                    _ => 4000,
                };
                tokio::time::sleep(Duration::from_millis(sleep_ms)).await;
            }
        });
    }
}
