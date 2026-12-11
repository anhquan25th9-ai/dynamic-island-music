use async_trait::async_trait;
use rand::Rng;
use reqwest::Client;
use serde::Deserialize;
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::{debug, info, warn};
use url::Url;

use crate::ipc::{MusicSource, PlaylistSummary, Track};
use crate::providers::auth::{
    delete_secret, generate_pkce_pair, load_token, save_token, wait_for_oauth_callback, StoredToken,
};
use crate::providers::{MusicProvider, PlaybackSnapshot, ProviderError};

const SPOTIFY_KEYRING_ACCOUNT: &str = "spotify_oauth_token";
const SPOTIFY_CALLBACK_PORT: u16 = 28471;
const SPOTIFY_REDIRECT_URI: &str = "http://127.0.0.1:28471/callback";
const SPOTIFY_SCOPES: &str = "user-read-playback-state user-modify-playback-state user-read-currently-playing playlist-read-private playlist-read-collaborative playlist-modify-private playlist-modify-public user-library-read user-library-modify";

pub struct SpotifyProvider {
    http: Client,
    token: Arc<Mutex<Option<StoredToken>>>,
}

impl SpotifyProvider {
    pub fn new() -> Self {
        let cached = load_token(SPOTIFY_KEYRING_ACCOUNT);
        Self {
            http: Client::builder()
                .user_agent("DynamicIslandMusic/0.1.0")
                .build()
                .expect("Failed to build reqwest client"),
            token: Arc::new(Mutex::new(cached)),
        }
    }

    pub async fn has_client_id(&self) -> bool {
        let guard = self.token.lock().await;
        guard
            .as_ref()
            .and_then(|t| t.client_id.as_ref())
            .map(|c| !c.is_empty())
            .unwrap_or(false)
    }

    /// Runs the full Desktop OAuth2 PKCE flow:
    /// 1. Opens Spotify authorize URL in the system browser
    /// 2. Spins up an ephemeral localhost callback listener (closed immediately after receiving code)
    /// 3. Exchanges code + verifier for access/refresh tokens and saves them in OS keyring.
    pub async fn authenticate_pkce(&self, client_id: String) -> Result<(), ProviderError> {
        let client_id = client_id.trim().to_string();
        if client_id.is_empty() {
            return Err(ProviderError::Auth("Spotify Client ID is required".to_string()));
        }

        let (verifier, challenge) = generate_pkce_pair();
        let state: String = (0..24)
            .map(|_| {
                let idx = rand::thread_rng().gen_range(0..36);
                b"abcdefghijklmnopqrstuvwxyz0123456789"[idx] as char
            })
            .collect();

        let mut auth_url = Url::parse("https://accounts.spotify.com/authorize")
            .map_err(|e| ProviderError::Auth(e.to_string()))?;
        auth_url
            .query_pairs_mut()
            .append_pair("client_id", &client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", SPOTIFY_REDIRECT_URI)
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &challenge)
            .append_pair("state", &state)
            .append_pair("scope", SPOTIFY_SCOPES);

        // Open browser using OS default handler (Windows start / macOS open / Linux xdg-open)
        open_external_url(auth_url.as_str())?;

        // Wait up to 180 seconds for callback; TCP listener closes immediately upon completion
        let code = wait_for_oauth_callback(SPOTIFY_CALLBACK_PORT, &state, 180).await?;

        let resp = self
            .http
            .post("https://accounts.spotify.com/api/token")
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code.as_str()),
                ("redirect_uri", SPOTIFY_REDIRECT_URI),
                ("client_id", client_id.as_str()),
                ("code_verifier", verifier.as_str()),
            ])
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }

        let payload: SpotifyTokenResponse = resp.json().await?;
        let stored = StoredToken {
            access_token: payload.access_token,
            refresh_token: payload.refresh_token,
            expires_at_unix: chrono::Utc::now().timestamp() + payload.expires_in,
            client_id: Some(client_id),
        };

        save_token(SPOTIFY_KEYRING_ACCOUNT, &stored)?;
        *self.token.lock().await = Some(stored);
        info!("Spotify PKCE authentication completed and saved to keyring");
        Ok(())
    }

    pub async fn logout(&self) -> Result<(), ProviderError> {
        *self.token.lock().await = None;
        delete_secret(SPOTIFY_KEYRING_ACCOUNT)
    }

    pub async fn play_track_id(&self, track_id: &str) -> Result<(), ProviderError> {
        let token = self.valid_access_token().await?;
        let uri = if track_id.starts_with("spotify:track:") {
            track_id.to_string()
        } else {
            format!("spotify:track:{}", track_id)
        };
        let resp = self
            .http
            .put("https://api.spotify.com/v1/me/player/play")
            .bearer_auth(&token)
            .json(&serde_json::json!({ "uris": [uri] }))
            .send()
            .await?;
        if resp.status().as_u16() == 404 {
            return Err(ProviderError::NoActiveDevice);
        }
        if !resp.status().is_success() && resp.status().as_u16() != 204 {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }
        Ok(())
    }

    async fn valid_access_token(&self) -> Result<String, ProviderError> {
        let mut guard = self.token.lock().await;
        let current = guard
            .clone()
            .ok_or_else(|| ProviderError::NotAuthenticated("Spotify".to_string()))?;

        if !current.is_expired() {
            return Ok(current.access_token);
        }

        let refresh_token = current
            .refresh_token
            .clone()
            .ok_or_else(|| ProviderError::Auth("Spotify token expired and no refresh token available".to_string()))?;
        let client_id = current
            .client_id
            .clone()
            .ok_or_else(|| ProviderError::Auth("Missing Spotify Client ID for refresh".to_string()))?;

        debug!("Refreshing expired Spotify access token");
        let resp = self
            .http
            .post("https://accounts.spotify.com/api/token")
            .form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token.as_str()),
                ("client_id", client_id.as_str()),
            ])
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            warn!("Spotify token refresh failed ({}): {}", status, message);
            return Err(ProviderError::Api { status, message });
        }

        let refreshed: SpotifyTokenResponse = resp.json().await?;
        let updated = StoredToken {
            access_token: refreshed.access_token.clone(),
            refresh_token: refreshed.refresh_token.or(Some(refresh_token)),
            expires_at_unix: chrono::Utc::now().timestamp() + refreshed.expires_in,
            client_id: Some(client_id),
        };
        save_token(SPOTIFY_KEYRING_ACCOUNT, &updated)?;
        *guard = Some(updated);
        Ok(refreshed.access_token)
    }

    fn map_spotify_track(item: SpotifyTrackItem) -> Track {
        let artist = item
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let cover_url = item
            .album
            .as_ref()
            .and_then(|al| al.images.first())
            .map(|img| img.url.clone());

        Track {
            id: item.id,
            source: MusicSource::Spotify,
            title: item.name,
            artist,
            album: item.album.map(|a| a.name),
            duration_ms: item.duration_ms,
            cover_url,
            isrc: item.external_ids.and_then(|ids| ids.isrc),
            stream_url: None,
            external_url: item.external_urls.and_then(|u| u.spotify),
        }
    }
}

#[async_trait]
impl MusicProvider for SpotifyProvider {
    fn source(&self) -> MusicSource {
        MusicSource::Spotify
    }

    async fn is_authenticated(&self) -> bool {
        self.token.lock().await.is_some()
    }

    async fn get_playback_state(&self) -> Result<Option<PlaybackSnapshot>, ProviderError> {
        let token = self.valid_access_token().await?;
        let resp = self
            .http
            .get("https://api.spotify.com/v1/me/player")
            .bearer_auth(&token)
            .send()
            .await?;

        if resp.status().as_u16() == 204 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }

        let state: SpotifyPlayerResponse = resp.json().await?;
        let volume = state
            .device
            .and_then(|d| d.volume_percent)
            .unwrap_or(80)
            .min(100) as u8;

        Ok(Some(PlaybackSnapshot {
            is_playing: state.is_playing,
            track: state.item.map(Self::map_spotify_track),
            progress_ms: state.progress_ms.unwrap_or(0),
            volume_percent: volume,
        }))
    }

    async fn toggle_play(&self) -> Result<bool, ProviderError> {
        let token = self.valid_access_token().await?;
        let current = self.get_playback_state().await?;
        let currently_playing = current.as_ref().map(|s| s.is_playing).unwrap_or(false);

        let endpoint = if currently_playing {
            "https://api.spotify.com/v1/me/player/pause"
        } else {
            "https://api.spotify.com/v1/me/player/play"
        };

        let resp = self
            .http
            .put(endpoint)
            .bearer_auth(&token)
            .header("Content-Length", "0")
            .send()
            .await?;

        if resp.status().as_u16() == 404 {
            return Err(ProviderError::NoActiveDevice);
        }
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }

        Ok(!currently_playing)
    }

    async fn next_track(&self) -> Result<(), ProviderError> {
        let token = self.valid_access_token().await?;
        let resp = self
            .http
            .post("https://api.spotify.com/v1/me/player/next")
            .bearer_auth(&token)
            .header("Content-Length", "0")
            .send()
            .await?;
        if !resp.status().is_success() && resp.status().as_u16() != 204 {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }
        Ok(())
    }

    async fn prev_track(&self) -> Result<(), ProviderError> {
        let token = self.valid_access_token().await?;
        let resp = self
            .http
            .post("https://api.spotify.com/v1/me/player/previous")
            .bearer_auth(&token)
            .header("Content-Length", "0")
            .send()
            .await?;
        if !resp.status().is_success() && resp.status().as_u16() != 204 {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }
        Ok(())
    }

    async fn seek(&self, position_ms: u64) -> Result<(), ProviderError> {
        let token = self.valid_access_token().await?;
        let resp = self
            .http
            .put("https://api.spotify.com/v1/me/player/seek")
            .query(&[("position_ms", position_ms.to_string())])
            .bearer_auth(&token)
            .header("Content-Length", "0")
            .send()
            .await?;
        if !resp.status().is_success() && resp.status().as_u16() != 204 {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }
        Ok(())
    }

    async fn set_volume(&self, volume_percent: u8) -> Result<(), ProviderError> {
        let token = self.valid_access_token().await?;
        let clamped = volume_percent.min(100);
        let resp = self
            .http
            .put("https://api.spotify.com/v1/me/player/volume")
            .query(&[("volume_percent", clamped.to_string())])
            .bearer_auth(&token)
            .header("Content-Length", "0")
            .send()
            .await?;
        if !resp.status().is_success() && resp.status().as_u16() != 204 {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }
        Ok(())
    }

    async fn get_playlists(&self) -> Result<Vec<PlaylistSummary>, ProviderError> {
        let token = self.valid_access_token().await?;
        let resp = self
            .http
            .get("https://api.spotify.com/v1/me/playlists")
            .query(&[("limit", "50")])
            .bearer_auth(&token)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }

        let payload: SpotifyPlaylistsResponse = resp.json().await?;
        Ok(payload
            .items
            .into_iter()
            .map(|p| PlaylistSummary {
                id: p.id,
                source: MusicSource::Spotify,
                name: p.name,
                track_count: p.tracks.total,
                cover_url: p.images.and_then(|imgs| imgs.into_iter().next().map(|i| i.url)),
            })
            .collect())
    }

    async fn get_playlist_tracks(&self, playlist_id: &str) -> Result<Vec<Track>, ProviderError> {
        let token = self.valid_access_token().await?;
        let mut tracks = Vec::new();
        let mut next_url = Some(format!(
            "https://api.spotify.com/v1/playlists/{}/tracks?limit=100",
            playlist_id
        ));

        while let Some(url) = next_url {
            let resp = self.http.get(&url).bearer_auth(&token).send().await?;
            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let message = resp.text().await.unwrap_or_default();
                return Err(ProviderError::Api { status, message });
            }
            let page: SpotifyPlaylistTracksResponse = resp.json().await?;
            for entry in page.items {
                if let Some(item) = entry.track {
                    if !item.id.is_empty() {
                        tracks.push(Self::map_spotify_track(item));
                    }
                }
            }
            next_url = page.next;
        }
        Ok(tracks)
    }

    async fn search_tracks(&self, query: &str, limit: usize) -> Result<Vec<Track>, ProviderError> {
        let token = self.valid_access_token().await?;
        let resp = self
            .http
            .get("https://api.spotify.com/v1/search")
            .query(&[
                ("q", query),
                ("type", "track"),
                ("limit", &limit.min(20).to_string()),
            ])
            .bearer_auth(&token)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }

        let payload: SpotifySearchResponse = resp.json().await?;
        Ok(payload
            .tracks
            .items
            .into_iter()
            .map(Self::map_spotify_track)
            .collect())
    }

    async fn add_tracks_to_playlist(
        &self,
        playlist_id: &str,
        track_ids: &[String],
    ) -> Result<usize, ProviderError> {
        if track_ids.is_empty() {
            return Ok(0);
        }
        let token = self.valid_access_token().await?;
        let mut added = 0;

        for chunk in track_ids.chunks(100) {
            let uris: Vec<String> = chunk
                .iter()
                .map(|id| {
                    if id.starts_with("spotify:track:") {
                        id.clone()
                    } else {
                        format!("spotify:track:{}", id)
                    }
                })
                .collect();

            let resp = self
                .http
                .post(format!(
                    "https://api.spotify.com/v1/playlists/{}/tracks",
                    playlist_id
                ))
                .bearer_auth(&token)
                .json(&serde_json::json!({ "uris": uris }))
                .send()
                .await?;

            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let message = resp.text().await.unwrap_or_default();
                return Err(ProviderError::Api { status, message });
            }
            added += chunk.len();
        }
        Ok(added)
    }

    async fn toggle_like(
        &self,
        track_id: &str,
        currently_liked: bool,
    ) -> Result<bool, ProviderError> {
        let token = self.valid_access_token().await?;
        let req = if currently_liked {
            self.http.delete("https://api.spotify.com/v1/me/tracks")
        } else {
            self.http.put("https://api.spotify.com/v1/me/tracks")
        };
        let resp = req
            .query(&[("ids", track_id)])
            .bearer_auth(&token)
            .header("Content-Length", "0")
            .send()
            .await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }
        Ok(!currently_liked)
    }

    async fn get_queue(&self) -> Result<Vec<Track>, ProviderError> {
        let token = self.valid_access_token().await?;
        let resp = self
            .http
            .get("https://api.spotify.com/v1/me/player/queue")
            .bearer_auth(&token)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Ok(Vec::new());
        }
        let payload: SpotifyQueueResponse = resp.json().await?;
        Ok(payload
            .queue
            .into_iter()
            .take(15)
            .map(Self::map_spotify_track)
            .collect())
    }
}

fn open_external_url(url: &str) -> Result<(), ProviderError> {
    #[cfg(target_os = "windows")]
    {
        // Use rundll32 directly instead of `cmd /C start` so `&` query separators in OAuth URLs
        // are never split or truncated by cmd.exe.
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
            .map_err(|e| ProviderError::Auth(format!("Failed to open browser: {}", e)))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| ProviderError::Auth(format!("Failed to open browser: {}", e)))?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| ProviderError::Auth(format!("Failed to open browser: {}", e)))?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct SpotifyTokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: i64,
}

#[derive(Deserialize)]
struct SpotifyPlayerResponse {
    is_playing: bool,
    progress_ms: Option<u64>,
    device: Option<SpotifyDevice>,
    item: Option<SpotifyTrackItem>,
}

#[derive(Deserialize)]
struct SpotifyDevice {
    volume_percent: Option<u32>,
}

#[derive(Deserialize)]
struct SpotifyTrackItem {
    id: String,
    name: String,
    duration_ms: u64,
    artists: Vec<SpotifyArtist>,
    album: Option<SpotifyAlbum>,
    external_ids: Option<SpotifyExternalIds>,
    external_urls: Option<SpotifyExternalUrls>,
}

#[derive(Deserialize)]
struct SpotifyArtist {
    name: String,
}

#[derive(Deserialize)]
struct SpotifyAlbum {
    name: String,
    images: Vec<SpotifyImage>,
}

#[derive(Deserialize)]
struct SpotifyImage {
    url: String,
}

#[derive(Deserialize)]
struct SpotifyExternalIds {
    isrc: Option<String>,
}

#[derive(Deserialize)]
struct SpotifyExternalUrls {
    spotify: Option<String>,
}

#[derive(Deserialize)]
struct SpotifyPlaylistsResponse {
    items: Vec<SpotifyPlaylistItem>,
}

#[derive(Deserialize)]
struct SpotifyPlaylistItem {
    id: String,
    name: String,
    tracks: SpotifyPlaylistTracksMeta,
    images: Option<Vec<SpotifyImage>>,
}

#[derive(Deserialize)]
struct SpotifyPlaylistTracksMeta {
    total: usize,
}

#[derive(Deserialize)]
struct SpotifyPlaylistTracksResponse {
    items: Vec<SpotifyPlaylistTrackEntry>,
    next: Option<String>,
}

#[derive(Deserialize)]
struct SpotifyPlaylistTrackEntry {
    track: Option<SpotifyTrackItem>,
}

#[derive(Deserialize)]
struct SpotifySearchResponse {
    tracks: SpotifySearchTracks,
}

#[derive(Deserialize)]
struct SpotifySearchTracks {
    items: Vec<SpotifyTrackItem>,
}

#[derive(Deserialize)]
struct SpotifyQueueResponse {
    queue: Vec<SpotifyTrackItem>,
}
