use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::{debug, info, warn};

use crate::ipc::{MusicSource, PlaylistSummary, SoundCloudAudioStream, Track};
use crate::providers::auth::{delete_secret, load_secret, save_secret};
use crate::providers::{MusicProvider, PlaybackSnapshot, ProviderError};

const SOUNDCLOUD_OAUTH_ACCOUNT: &str = "soundcloud_oauth_token";
const SOUNDCLOUD_CLIENT_ID_ACCOUNT: &str = "soundcloud_client_id";

struct SoundCloudQueueState {
    queue: Vec<Track>,
    current_index: Option<usize>,
}

pub struct SoundCloudProvider {
    http: Client,
    client_id: Arc<Mutex<Option<String>>>,
    oauth_token: Arc<Mutex<Option<String>>>,
    queue_state: Arc<Mutex<SoundCloudQueueState>>,
}

impl SoundCloudProvider {
    pub fn new() -> Self {
        let cached_client_id = load_secret(SOUNDCLOUD_CLIENT_ID_ACCOUNT);
        let cached_oauth = load_secret(SOUNDCLOUD_OAUTH_ACCOUNT);
        Self {
            http: Client::builder()
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
                .build()
                .expect("Failed to build SoundCloud HTTP client"),
            client_id: Arc::new(Mutex::new(cached_client_id)),
            oauth_token: Arc::new(Mutex::new(cached_oauth)),
            queue_state: Arc::new(Mutex::new(SoundCloudQueueState {
                queue: Vec::new(),
                current_index: None,
            })),
        }
    }

    pub async fn save_oauth_token(&self, token: Option<String>) -> Result<(), ProviderError> {
        self.ensure_client_id(false).await?;
        if let Some(tok) = token.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
            save_secret(SOUNDCLOUD_OAUTH_ACCOUNT, &tok)?;
            *self.oauth_token.lock().await = Some(tok);
        }
        Ok(())
    }

    pub async fn logout(&self) -> Result<(), ProviderError> {
        *self.oauth_token.lock().await = None;
        *self.client_id.lock().await = None;
        let _ = delete_secret(SOUNDCLOUD_OAUTH_ACCOUNT);
        let _ = delete_secret(SOUNDCLOUD_CLIENT_ID_ACCOUNT);
        Ok(())
    }

    /// Auto-discovers a public `client_id` from SoundCloud's web player JS bundles.
    /// When `force_refresh` is true, discards any stale cached ID and fetches a fresh one.
    pub async fn ensure_client_id(&self, force_refresh: bool) -> Result<String, ProviderError> {
        if !force_refresh {
            if let Some(id) = self.client_id.lock().await.clone() {
                return Ok(id);
            }
        }

        info!("Auto-discovering public SoundCloud client_id from web player...");
        let html = self
            .http
            .get("https://soundcloud.com")
            .send()
            .await?
            .text()
            .await?;

        let script_re = Regex::new(r#"https://a-v2\.sndcdn\.com/assets/[^"]+\.js"#)
            .expect("valid script regex");
        let cid_re = Regex::new(r#"client_id\s*[:=]\s*["']([a-zA-Z0-9]{20,40})["']"#)
            .expect("valid client_id regex");

        let script_urls: Vec<String> = script_re
            .find_iter(&html)
            .map(|m| m.as_str().to_string())
            .collect();

        for url in script_urls.into_iter().rev().take(12) {
            debug!("Scanning SoundCloud asset bundle: {}", url);
            if let Ok(resp) = self.http.get(&url).send().await {
                if let Ok(js) = resp.text().await {
                    if let Some(caps) = cid_re.captures(&js) {
                        let discovered = caps[1].to_string();
                        info!("Discovered fresh SoundCloud client_id");
                        let _ = save_secret(SOUNDCLOUD_CLIENT_ID_ACCOUNT, &discovered);
                        *self.client_id.lock().await = Some(discovered.clone());
                        return Ok(discovered);
                    }
                }
            }
        }

        Err(ProviderError::Auth(
            "Unable to auto-extract SoundCloud client_id from web player".to_string(),
        ))
    }

    pub async fn record_track_in_queue(&self, track: Track) {
        let mut q = self.queue_state.lock().await;
        if let Some(pos) = q.queue.iter().position(|t| t.id == track.id) {
            q.current_index = Some(pos);
        } else {
            q.queue.push(track);
            q.current_index = Some(q.queue.len() - 1);
        }
    }

    pub async fn step_queue(&self, forward: bool) -> Option<Track> {
        let mut q = self.queue_state.lock().await;
        if q.queue.is_empty() {
            return None;
        }
        let next_idx = if forward {
            match q.current_index {
                Some(idx) if idx + 1 < q.queue.len() => idx + 1,
                _ => 0,
            }
        } else {
            match q.current_index {
                Some(0) | None => q.queue.len() - 1,
                Some(idx) => idx - 1,
            }
        };
        q.current_index = Some(next_idx);
        q.queue.get(next_idx).cloned()
    }

    /// Resolves and concurrently downloads the SoundCloud audio stream (HLS fMP4/AAC or progressive MP3)
    /// and returns ordered base64 segments for zero-failure playback in WebView2 MSE / `<audio>`.
    pub async fn fetch_audio_stream(
        &self,
        track_id: &str,
    ) -> Result<SoundCloudAudioStream, ProviderError> {
        let mut client_id = self.ensure_client_id(false).await?;
        let url = format!("https://api-v2.soundcloud.com/tracks/{}", track_id);

        let mut resp = self
            .http
            .get(&url)
            .query(&[("client_id", client_id.as_str())])
            .send()
            .await?;

        // Auto-recover if cached client_id expired (401/403)
        if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
            client_id = self.ensure_client_id(true).await?;
            resp = self
                .http
                .get(&url)
                .query(&[("client_id", client_id.as_str())])
                .send()
                .await?;
        }

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }

        let sc_track: ScTrack = resp.json().await?;
        let track_auth = sc_track.track_authorization.unwrap_or_default();
        let transcodings = sc_track
            .media
            .map(|m| m.transcodings)
            .unwrap_or_default();

        // Priority: 1. progressive MP3, 2. HLS fMP4/AAC (audio/mp4), 3. HLS MP3
        let preferred = transcodings
            .iter()
            .find(|t| t.format.protocol == "progressive")
            .or_else(|| {
                transcodings.iter().find(|t| {
                    t.format.protocol == "hls"
                        && t.format
                            .mime_type
                            .as_deref()
                            .map(|m| m.contains("mp4"))
                            .unwrap_or(false)
                })
            })
            .or_else(|| {
                transcodings.iter().find(|t| {
                    t.format.protocol == "hls"
                        && t.format
                            .mime_type
                            .as_deref()
                            .map(|m| m.contains("mpeg") && !m.contains("mpegurl"))
                            .unwrap_or(false)
                })
            })
            .ok_or_else(|| {
                ProviderError::Audio("Track has no playable public stream (Go+ or geo-restricted)".to_string())
            })?;

        let mut media_req = self.http.get(&preferred.url).query(&[
            ("client_id", client_id.as_str()),
            ("track_authorization", track_auth.as_str()),
        ]);
        if let Some(oauth) = self.oauth_token.lock().await.clone() {
            media_req = media_req.header("Authorization", format!("OAuth {}", oauth));
        }

        let media_resp = media_req.send().await?;
        if !media_resp.status().is_success() {
            return Err(ProviderError::Audio(format!(
                "SoundCloud stream auth failed ({})",
                media_resp.status().as_u16()
            )));
        }
        let stream_resp: ScStreamUrlResponse = media_resp.json().await?;

        if preferred.format.protocol == "progressive" {
            let bytes = self.http.get(&stream_resp.url).send().await?.bytes().await?;
            return Ok(SoundCloudAudioStream {
                track_id: track_id.to_string(),
                mime_type: "audio/mpeg".to_string(),
                is_mse_fmp4: false,
                segments_b64: vec![BASE64.encode(&bytes)],
            });
        }

        // Download HLS M3U8 manifest
        let m3u8_text = self.http.get(&stream_resp.url).send().await?.text().await?;
        let map_re = Regex::new(r#"#EXT-X-MAP:URI="([^"]+)""#).expect("valid map regex");

        let mut segment_urls: Vec<String> = Vec::new();
        let has_init_map = if let Some(caps) = map_re.captures(&m3u8_text) {
            segment_urls.push(caps[1].to_string());
            true
        } else {
            false
        };

        for line in m3u8_text.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                segment_urls.push(trimmed.to_string());
            }
        }

        if segment_urls.is_empty() {
            return Err(ProviderError::Audio("Empty HLS playlist from SoundCloud".to_string()));
        }

        // Download all segments concurrently (up to 10 parallel fetches) preserving exact order
        let semaphore = Arc::new(tokio::sync::Semaphore::new(10));
        let mut join_set = tokio::task::JoinSet::new();

        for (idx, seg_url) in segment_urls.into_iter().enumerate() {
            let client = self.http.clone();
            let sem = Arc::clone(&semaphore);
            join_set.spawn(async move {
                let _permit = sem.acquire().await.ok()?;
                let bytes = client.get(&seg_url).send().await.ok()?.bytes().await.ok()?;
                Some((idx, BASE64.encode(&bytes)))
            });
        }

        let mut ordered: Vec<(usize, String)> = Vec::new();
        while let Some(res) = join_set.join_next().await {
            if let Ok(Some(item)) = res {
                ordered.push(item);
            }
        }
        ordered.sort_by_key(|(idx, _)| *idx);

        if ordered.is_empty() {
            return Err(ProviderError::Audio("Failed to download audio segments".to_string()));
        }

        let mime_type = preferred
            .format
            .mime_type
            .clone()
            .unwrap_or_else(|| r#"audio/mp4; codecs="mp4a.40.2""#.to_string());

        Ok(SoundCloudAudioStream {
            track_id: track_id.to_string(),
            mime_type,
            is_mse_fmp4: has_init_map,
            segments_b64: ordered.into_iter().map(|(_, b64)| b64).collect(),
        })
    }

    fn map_sc_track(item: ScTrack) -> Track {
        let cover_url = item
            .artwork_url
            .map(|u| u.replace("-large.", "-t500x500."))
            .or_else(|| item.user.avatar_url.clone());

        Track {
            id: item.id.to_string(),
            source: MusicSource::Soundcloud,
            title: item.title,
            artist: item.user.username,
            album: None,
            duration_ms: item.duration,
            cover_url,
            isrc: item.publisher_metadata.and_then(|p| p.isrc),
            stream_url: None,
            external_url: item.permalink_url,
        }
    }
}

#[async_trait]
impl MusicProvider for SoundCloudProvider {
    fn source(&self) -> MusicSource {
        MusicSource::Soundcloud
    }

    async fn is_authenticated(&self) -> bool {
        self.oauth_token.lock().await.is_some() || self.client_id.lock().await.is_some()
    }

    async fn get_playback_state(&self) -> Result<Option<PlaybackSnapshot>, ProviderError> {
        // SoundCloud playback state is driven natively by WebView2 MSE audio element
        Ok(None)
    }

    async fn toggle_play(&self) -> Result<bool, ProviderError> {
        Ok(true)
    }

    async fn next_track(&self) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn prev_track(&self) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn seek(&self, _position_ms: u64) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn set_volume(&self, _volume_percent: u8) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn get_playlists(&self) -> Result<Vec<PlaylistSummary>, ProviderError> {
        let client_id = self.ensure_client_id(false).await?;
        let oauth = self.oauth_token.lock().await.clone();

        let Some(token) = oauth else {
            return Err(ProviderError::NotAuthenticated(
                "SoundCloud OAuth token required to list personal playlists".to_string(),
            ));
        };

        let resp = self
            .http
            .get("https://api-v2.soundcloud.com/me/library/all")
            .query(&[("client_id", client_id.as_str()), ("limit", "50")])
            .header("Authorization", format!("OAuth {}", token))
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }

        let payload: ScLibraryResponse = resp.json().await?;
        let playlists = payload
            .collection
            .into_iter()
            .filter_map(|entry| entry.playlist)
            .map(|p| PlaylistSummary {
                id: p.id.to_string(),
                source: MusicSource::Soundcloud,
                name: p.title,
                track_count: p.track_count.unwrap_or(0),
                cover_url: p.artwork_url,
            })
            .collect();
        Ok(playlists)
    }

    async fn get_playlist_tracks(&self, playlist_id: &str) -> Result<Vec<Track>, ProviderError> {
        let client_id = self.ensure_client_id(false).await?;
        let mut req = self
            .http
            .get(format!(
                "https://api-v2.soundcloud.com/playlists/{}",
                playlist_id
            ))
            .query(&[("client_id", client_id.as_str())]);

        if let Some(oauth) = self.oauth_token.lock().await.clone() {
            req = req.header("Authorization", format!("OAuth {}", oauth));
        }

        let resp = req.send().await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }

        let playlist: ScPlaylistDetail = resp.json().await?;
        let mut resolved_tracks = Vec::new();
        let mut stub_ids = Vec::new();

        for item in playlist.tracks {
            if let Some(title) = item.title {
                resolved_tracks.push(Track {
                    id: item.id.to_string(),
                    source: MusicSource::Soundcloud,
                    title,
                    artist: item
                        .user
                        .as_ref()
                        .map(|u| u.username.clone())
                        .unwrap_or_else(|| "Unknown Artist".to_string()),
                    album: None,
                    duration_ms: item.duration.unwrap_or(0),
                    cover_url: item.artwork_url.map(|u| u.replace("-large.", "-t500x500.")),
                    isrc: item.publisher_metadata.and_then(|p| p.isrc),
                    stream_url: None,
                    external_url: item.permalink_url,
                });
            } else {
                stub_ids.push(item.id.to_string());
            }
        }

        for chunk in stub_ids.chunks(50) {
            let ids = chunk.join(",");
            if let Ok(batch_resp) = self
                .http
                .get("https://api-v2.soundcloud.com/tracks")
                .query(&[("ids", ids.as_str()), ("client_id", client_id.as_str())])
                .send()
                .await
            {
                if let Ok(batch_tracks) = batch_resp.json::<Vec<ScTrack>>().await {
                    resolved_tracks.extend(batch_tracks.into_iter().map(Self::map_sc_track));
                }
            }
        }

        Ok(resolved_tracks)
    }

    async fn search_tracks(&self, query: &str, limit: usize) -> Result<Vec<Track>, ProviderError> {
        let mut client_id = self.ensure_client_id(false).await?;
        let mut resp = self
            .http
            .get("https://api-v2.soundcloud.com/search/tracks")
            .query(&[
                ("q", query),
                ("client_id", client_id.as_str()),
                ("limit", &limit.min(20).to_string()),
            ])
            .send()
            .await?;

        if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
            client_id = self.ensure_client_id(true).await?;
            resp = self
                .http
                .get("https://api-v2.soundcloud.com/search/tracks")
                .query(&[
                    ("q", query),
                    ("client_id", client_id.as_str()),
                    ("limit", &limit.min(20).to_string()),
                ])
                .send()
                .await?;
        }

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }

        let payload: ScSearchResponse = resp.json().await?;
        Ok(payload
            .collection
            .into_iter()
            .filter(|t| t.streamable.unwrap_or(true))
            .map(Self::map_sc_track)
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
        let client_id = self.ensure_client_id(false).await?;
        let oauth = self.oauth_token.lock().await.clone().ok_or_else(|| {
            ProviderError::NotAuthenticated(
                "SoundCloud OAuth token required to modify playlists".to_string(),
            )
        })?;

        let existing = self.get_playlist_tracks(playlist_id).await?;
        let mut combined: Vec<u64> = existing
            .into_iter()
            .filter_map(|t| t.id.parse::<u64>().ok())
            .collect();

        let mut added = 0;
        for id in track_ids {
            if let Ok(parsed) = id.parse::<u64>() {
                if !combined.contains(&parsed) {
                    combined.push(parsed);
                    added += 1;
                }
            }
        }

        let resp = self
            .http
            .put(format!(
                "https://api-v2.soundcloud.com/playlists/{}",
                playlist_id
            ))
            .query(&[("client_id", client_id.as_str())])
            .header("Authorization", format!("OAuth {}", oauth))
            .json(&serde_json::json!({ "playlist": { "tracks": combined } }))
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            warn!("SoundCloud playlist update failed ({}): {}", status, message);
            return Err(ProviderError::Api { status, message });
        }

        Ok(added)
    }

    async fn toggle_like(
        &self,
        track_id: &str,
        currently_liked: bool,
    ) -> Result<bool, ProviderError> {
        let client_id = self.ensure_client_id(false).await?;
        let Some(oauth) = self.oauth_token.lock().await.clone() else {
            return Ok(!currently_liked);
        };
        let url = format!(
            "https://api-v2.soundcloud.com/users/me/track_likes/{}",
            track_id
        );
        let req = if currently_liked {
            self.http.delete(&url)
        } else {
            self.http.put(&url)
        };
        let _ = req
            .query(&[("client_id", client_id.as_str())])
            .header("Authorization", format!("OAuth {}", oauth))
            .send()
            .await;
        Ok(!currently_liked)
    }

    async fn get_queue(&self) -> Result<Vec<Track>, ProviderError> {
        let q = self.queue_state.lock().await;
        let start = q.current_index.map(|i| i + 1).unwrap_or(0);
        if start >= q.queue.len() {
            return Ok(Vec::new());
        }
        Ok(q.queue[start..].to_vec())
    }
}

#[derive(Deserialize)]
struct ScSearchResponse {
    collection: Vec<ScTrack>,
}

#[derive(Deserialize)]
struct ScTrack {
    id: u64,
    title: String,
    duration: u64,
    artwork_url: Option<String>,
    permalink_url: Option<String>,
    track_authorization: Option<String>,
    streamable: Option<bool>,
    user: ScUser,
    media: Option<ScMedia>,
    publisher_metadata: Option<ScPublisherMetadata>,
}

#[derive(Deserialize)]
struct ScUser {
    username: String,
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct ScMedia {
    transcodings: Vec<ScTranscoding>,
}

#[derive(Deserialize)]
struct ScTranscoding {
    url: String,
    format: ScFormat,
}

#[derive(Deserialize)]
struct ScFormat {
    protocol: String,
    mime_type: Option<String>,
}

#[derive(Deserialize)]
struct ScPublisherMetadata {
    isrc: Option<String>,
}

#[derive(Deserialize)]
struct ScStreamUrlResponse {
    url: String,
}

#[derive(Deserialize)]
struct ScLibraryResponse {
    collection: Vec<ScLibraryEntry>,
}

#[derive(Deserialize)]
struct ScLibraryEntry {
    playlist: Option<ScPlaylistSummary>,
}

#[derive(Deserialize)]
struct ScPlaylistSummary {
    id: u64,
    title: String,
    track_count: Option<usize>,
    artwork_url: Option<String>,
}

#[derive(Deserialize)]
struct ScPlaylistDetail {
    tracks: Vec<ScPartialTrack>,
}

#[derive(Deserialize)]
struct ScPartialTrack {
    id: u64,
    title: Option<String>,
    duration: Option<u64>,
    artwork_url: Option<String>,
    permalink_url: Option<String>,
    user: Option<ScUser>,
    publisher_metadata: Option<ScPublisherMetadata>,
}
