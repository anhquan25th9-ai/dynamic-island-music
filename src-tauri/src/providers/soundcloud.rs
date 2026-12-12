use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tracing::{debug, info, warn};

use crate::ipc::{MusicSource, PlaylistSummary, SoundCloudAudioStream, Track};
use crate::providers::auth::{delete_secret, load_secret, save_secret};
use crate::providers::{MusicProvider, PlaybackSnapshot, ProviderError};

const SOUNDCLOUD_OAUTH_ACCOUNT: &str = "soundcloud_oauth_token";
const SOUNDCLOUD_CLIENT_ID_ACCOUNT: &str = "soundcloud_client_id";
const STREAM_CACHE_TTL_SECS: u64 = 12 * 60;
const MAX_AUDIO_CACHE_BYTES: u64 = 300 * 1024 * 1024; // 300 MB LRU disk cache

struct SoundCloudQueueState {
    queue: Vec<Track>,
    current_index: Option<usize>,
}

#[derive(Clone)]
pub struct SoundCloudProvider {
    http: Client,
    client_id: Arc<Mutex<Option<String>>>,
    oauth_token: Arc<Mutex<Option<String>>>,
    queue_state: Arc<Mutex<SoundCloudQueueState>>,
    stream_cache: Arc<Mutex<HashMap<String, (Instant, SoundCloudAudioStream)>>>,
}

impl SoundCloudProvider {
    pub fn new() -> Self {
        let cached_client_id = load_secret(SOUNDCLOUD_CLIENT_ID_ACCOUNT);
        let cached_oauth = load_secret(SOUNDCLOUD_OAUTH_ACCOUNT);
        Self {
            http: Client::builder()
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
                .http1_only()
                .pool_idle_timeout(Duration::from_secs(25))
                .connect_timeout(Duration::from_secs(15))
                .timeout(Duration::from_secs(60))
                .build()
                .expect("Failed to build SoundCloud HTTP client"),
            client_id: Arc::new(Mutex::new(cached_client_id)),
            oauth_token: Arc::new(Mutex::new(cached_oauth)),
            queue_state: Arc::new(Mutex::new(SoundCloudQueueState {
                queue: Vec::new(),
                current_index: None,
            })),
            stream_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn audio_cache_dir() -> PathBuf {
        let mut dir = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
        dir.push("DynamicIslandMusic");
        dir.push("audio_cache");
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn sanitize_cache_id(track_id: &str) -> String {
        track_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect()
    }

    /// Returns a `data:audio/...;base64,...` URI if this track is already cached on local disk,
    /// enabling instant (~50ms) offline playback.
    pub fn get_cached_audio_data_url(&self, track_id: &str) -> Option<String> {
        let safe_id = Self::sanitize_cache_id(track_id);
        if safe_id.is_empty() {
            return None;
        }
        let dir = Self::audio_cache_dir();
        let candidates = [
            (dir.join(format!("{}.m4a", safe_id)), "audio/mp4"),
            (dir.join(format!("{}.mp3", safe_id)), "audio/mpeg"),
        ];
        for (path, mime) in candidates {
            if let Ok(bytes) = std::fs::read(&path) {
                if bytes.len() > 8_192 {
                    let b64 = BASE64_STANDARD.encode(&bytes);
                    return Some(format!("data:{};base64,{}", mime, b64));
                }
            }
        }
        None
    }

    fn save_audio_to_disk_cache(track_id: &str, bytes: &[u8], filename: &str) {
        if bytes.len() < 8_192 || bytes.len() > 24 * 1024 * 1024 {
            return;
        }
        let safe_id = Self::sanitize_cache_id(track_id);
        if safe_id.is_empty() {
            return;
        }
        let ext = if filename.ends_with(".mp3") { "mp3" } else { "m4a" };
        let dir = Self::audio_cache_dir();
        let target = dir.join(format!("{}.{}", safe_id, ext));
        let tmp = dir.join(format!("{}.{}.tmp", safe_id, ext));
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &target);
            Self::evict_audio_cache_if_needed(&dir);
        }
    }

    fn evict_audio_cache_if_needed(dir: &PathBuf) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
        let mut total: u64 = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                let len = meta.len();
                let modified = meta
                    .modified()
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                total = total.saturating_add(len);
                files.push((path, len, modified));
            }
        }
        if total <= MAX_AUDIO_CACHE_BYTES {
            return;
        }
        files.sort_by_key(|(_, _, modified)| *modified);
        for (path, len, _) in files {
            if total <= MAX_AUDIO_CACHE_BYTES {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
            }
        }
    }

    pub async fn peek_next_track(&self) -> Option<Track> {
        let q = self.queue_state.lock().await;
        match q.current_index {
            Some(idx) if idx + 1 < q.queue.len() => q.queue.get(idx + 1).cloned(),
            _ => None,
        }
    }

    /// Background warm-up: caches the current track's audio to disk (for instant replay)
    /// and pre-resolves the next queued track's stream URL into RAM.
    pub async fn prefetch_and_cache(&self, current_track_id: &str) {
        // 1. Pre-resolve next track's stream URL into RAM cache so Next is instant
        if let Some(next_track) = self.peek_next_track().await {
            if next_track.id != current_track_id {
                let _ = self.fetch_audio_stream(&next_track.id).await;
            }
        }

        // 2. Cache current track's audio bytes to local disk if not already cached
        if self.get_cached_audio_data_url(current_track_id).is_none() {
            if let Ok((bytes, filename, _mime)) = self.download_audio_bytes(current_track_id).await {
                Self::save_audio_to_disk_cache(current_track_id, &bytes, &filename);
            }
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

    pub async fn set_queue(&self, tracks: Vec<Track>) {
        let mut q = self.queue_state.lock().await;
        q.current_index = if tracks.is_empty() { None } else { Some(0) };
        q.queue = tracks;
    }

    pub async fn record_track_in_queue(&self, track: Track) {
        let mut q = self.queue_state.lock().await;
        if let Some(pos) = q.queue.iter().position(|t| t.id == track.id) {
            q.current_index = Some(pos);
        } else if q.queue.len() <= 1 {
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
                // Reached end of queue: return None so Auto-Play Related Radio fetches a fresh track
                _ => return None,
            }
        } else {
            match q.current_index {
                Some(0) | None => 0,
                Some(idx) => idx - 1,
            }
        };
        q.current_index = Some(next_idx);
        q.queue.get(next_idx).cloned()
    }

    async fn fetch_track_metadata(
        &self,
        track_id: &str,
        force_refresh_client_id: bool,
    ) -> Result<(String, ScTrack), ProviderError> {
        let mut client_id = self.ensure_client_id(force_refresh_client_id).await?;
        let url = format!("https://api-v2.soundcloud.com/tracks/{}", track_id);

        let mut resp = match self
            .http
            .get(&url)
            .query(&[("client_id", client_id.as_str())])
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(350)).await;
                self.http
                    .get(&url)
                    .query(&[("client_id", client_id.as_str())])
                    .send()
                    .await?
            }
        };

        // Auto-recover if cached client_id expired (401/403)
        if !force_refresh_client_id
            && (resp.status().as_u16() == 401 || resp.status().as_u16() == 403)
        {
            warn!(
                "SoundCloud track metadata returned {} for track {}; refreshing client_id",
                resp.status().as_u16(),
                track_id
            );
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
        Ok((client_id, sc_track))
    }

    fn transcoding_priority(t: &ScTranscoding) -> Option<u8> {
        let proto = t.format.protocol.as_str();
        if proto.contains("ctr-encrypted")
            || proto.contains("encrypted")
            || t.url.contains("ctr-encrypted")
        {
            return None;
        }
        if proto == "progressive" {
            return Some(0);
        }
        if proto == "hls" {
            let mime = t.format.mime_type.as_deref().unwrap_or("");
            if mime.contains("mp4") {
                return Some(1);
            }
            if mime.contains("mpeg") && !mime.contains("mpegurl") {
                return Some(2);
            }
        }
        None
    }

    fn is_preview_transcoding(t: &ScTranscoding) -> bool {
        t.snipped.unwrap_or(false) || t.url.contains("/preview/")
    }

    fn is_full_track(item: &ScTrack) -> bool {
        if item.policy.as_deref() == Some("SNIP") {
            return false;
        }
        if item.duration <= 31_000 {
            return false;
        }
        if let Some(ref media) = item.media {
            if !media.transcodings.is_empty()
                && media
                    .transcodings
                    .iter()
                    .all(|t| Self::is_preview_transcoding(t))
            {
                return false;
            }
        }
        true
    }

    fn filter_streamable_tracks(collection: Vec<ScTrack>, limit: usize) -> Vec<Track> {
        let streamable: Vec<ScTrack> = collection
            .into_iter()
            .filter(|t| t.streamable.unwrap_or(true))
            .collect();

        let has_full = streamable.iter().any(Self::is_full_track);
        streamable
            .into_iter()
            .filter(|t| !has_full || Self::is_full_track(t))
            .take(limit)
            .map(Self::map_sc_track)
            .collect()
    }

    fn select_playable_transcodings(transcodings: &[ScTranscoding]) -> Vec<ScTranscoding> {
        let mut eligible: Vec<(u8, bool, ScTranscoding)> = transcodings
            .iter()
            .filter_map(|t| {
                let priority = Self::transcoding_priority(t)?;
                let is_preview = Self::is_preview_transcoding(t);
                Some((priority, is_preview, t.clone()))
            })
            .collect();

        let has_full = eligible.iter().any(|(_, is_preview, _)| !*is_preview);
        if has_full {
            eligible.retain(|(_, is_preview, _)| !*is_preview);
        }

        eligible.sort_by_key(|(priority, is_preview, _)| (*is_preview, *priority));
        eligible.into_iter().map(|(_, _, t)| t).collect()
    }

    async fn resolve_media_stream_url(
        &self,
        media_url: &str,
        client_id: &str,
        track_auth: &str,
        oauth_token: Option<&str>,
    ) -> Result<Result<String, u16>, ProviderError> {
        let mut query = vec![("client_id", client_id)];
        if !track_auth.is_empty() {
            query.push(("track_authorization", track_auth));
        }

        let mut req = self.http.get(media_url).query(&query);
        if let Some(oauth) = oauth_token {
            req = req.header("Authorization", format!("OAuth {}", oauth));
        }

        let resp = req.send().await?;
        let status = resp.status().as_u16();
        if !resp.status().is_success() {
            return Ok(Err(status));
        }

        let stream_resp: ScStreamUrlResponse = resp.json().await?;
        let resolved = stream_resp.url.trim().to_string();
        if resolved.is_empty() {
            return Ok(Err(204));
        }
        Ok(Ok(resolved))
    }

    fn build_audio_stream(
        track_id: &str,
        transcoding: &ScTranscoding,
        stream_url: String,
    ) -> SoundCloudAudioStream {
        let is_hls = transcoding.format.protocol != "progressive";
        let mime_type = transcoding
            .format
            .mime_type
            .clone()
            .unwrap_or_else(|| {
                if is_hls {
                    r#"audio/mp4; codecs="mp4a.40.2""#.to_string()
                } else {
                    "audio/mpeg".to_string()
                }
            });

        SoundCloudAudioStream {
            track_id: track_id.to_string(),
            stream_url,
            is_hls,
            mime_type,
        }
    }

    /// Resolves a playable SoundCloud audio stream URL (progressive MP3 or HLS fMP4/AAC / MP3)
    /// for WebView2 MSE / `<audio>` playback, trying public unauthenticated requests first so
    /// stale OAuth tokens never break public tracks.
    pub async fn fetch_audio_stream(
        &self,
        track_id: &str,
    ) -> Result<SoundCloudAudioStream, ProviderError> {
        // Fast path: return cached signed stream URL if still fresh (< 12 min)
        {
            let guard = self.stream_cache.lock().await;
            if let Some((cached_at, stream)) = guard.get(track_id) {
                if cached_at.elapsed().as_secs() < STREAM_CACHE_TTL_SECS {
                    return Ok(stream.clone());
                }
            }
        }

        let resolved = self.fetch_audio_stream_uncached(track_id).await?;
        {
            let mut guard = self.stream_cache.lock().await;
            if guard.len() > 80 {
                guard.retain(|_, (ts, _)| ts.elapsed().as_secs() < STREAM_CACHE_TTL_SECS);
            }
            guard.insert(track_id.to_string(), (Instant::now(), resolved.clone()));
        }
        Ok(resolved)
    }

    async fn fetch_audio_stream_uncached(
        &self,
        track_id: &str,
    ) -> Result<SoundCloudAudioStream, ProviderError> {
        let (mut client_id, sc_track) = self.fetch_track_metadata(track_id, false).await?;
        let mut track_auth = sc_track.track_authorization.unwrap_or_default();
        let initial_transcodings = sc_track
            .media
            .map(|m| m.transcodings)
            .unwrap_or_default();

        let candidates = Self::select_playable_transcodings(&initial_transcodings);
        if candidates.is_empty() {
            return Err(ProviderError::Audio(
                "Track has no playable public stream (Go+ or geo-restricted)".to_string(),
            ));
        }

        let oauth_token = self.oauth_token.lock().await.clone();
        let mut refreshed_transcodings: Option<Vec<ScTranscoding>> = None;
        let mut last_status: Option<u16> = None;

        for candidate in &candidates {
            let mut active_candidate = candidate.clone();
            if let Some(ref fresh_list) = refreshed_transcodings {
                if let Some(matched) = fresh_list.iter().find(|t| {
                    t.format.protocol == candidate.format.protocol
                        && t.format.mime_type == candidate.format.mime_type
                }) {
                    active_candidate = matched.clone();
                }
            }

            // 1. Always try public request WITHOUT Authorization header first
            match self
                .resolve_media_stream_url(&active_candidate.url, &client_id, &track_auth, None)
                .await?
            {
                Ok(stream_url) => {
                    return Ok(Self::build_audio_stream(
                        track_id,
                        &active_candidate,
                        stream_url,
                    ));
                }
                Err(status) if status == 401 || status == 403 => {
                    warn!(
                        "SoundCloud media auth failed ({}) for track {} ({}); retrying with refreshed client_id",
                        status, track_id, active_candidate.format.protocol
                    );
                    last_status = Some(status);

                    // 2. Refresh client_id + track_authorization once and retry WITHOUT OAuth
                    if refreshed_transcodings.is_none() {
                        match self.fetch_track_metadata(track_id, true).await {
                            Ok((fresh_cid, fresh_track)) => {
                                client_id = fresh_cid;
                                track_auth = fresh_track.track_authorization.unwrap_or_default();
                                let fresh_all = fresh_track
                                    .media
                                    .map(|m| m.transcodings)
                                    .unwrap_or_default();
                                let fresh_playable =
                                    Self::select_playable_transcodings(&fresh_all);
                                if let Some(matched) = fresh_playable.iter().find(|t| {
                                    t.format.protocol == candidate.format.protocol
                                        && t.format.mime_type == candidate.format.mime_type
                                }) {
                                    active_candidate = matched.clone();
                                }
                                refreshed_transcodings = Some(fresh_playable);

                                match self
                                    .resolve_media_stream_url(
                                        &active_candidate.url,
                                        &client_id,
                                        &track_auth,
                                        None,
                                    )
                                    .await?
                                {
                                    Ok(stream_url) => {
                                        return Ok(Self::build_audio_stream(
                                            track_id,
                                            &active_candidate,
                                            stream_url,
                                        ));
                                    }
                                    Err(retry_status) => {
                                        last_status = Some(retry_status);
                                        if retry_status != 401 && retry_status != 403 {
                                            continue;
                                        }
                                    }
                                }
                            }
                            Err(err) => {
                                warn!(
                                    "Failed to refresh SoundCloud track metadata for {}: {}",
                                    track_id, err
                                );
                            }
                        }
                    }

                    // 3. Only if still unauthorized AND an OAuth token exists, retry WITH OAuth
                    if let Some(ref token) = oauth_token {
                        match self
                            .resolve_media_stream_url(
                                &active_candidate.url,
                                &client_id,
                                &track_auth,
                                Some(token.as_str()),
                            )
                            .await?
                        {
                            Ok(stream_url) => {
                                return Ok(Self::build_audio_stream(
                                    track_id,
                                    &active_candidate,
                                    stream_url,
                                ));
                            }
                            Err(oauth_status) => {
                                warn!(
                                    "SoundCloud OAuth media fallback failed ({}) for track {}",
                                    oauth_status, track_id
                                );
                                last_status = Some(oauth_status);
                            }
                        }
                    }
                }
                Err(status) => {
                    warn!(
                        "SoundCloud media request failed ({}) for track {} ({}); trying next transcoding",
                        status, track_id, active_candidate.format.protocol
                    );
                    last_status = Some(status);
                }
            }
        }

        Err(ProviderError::Audio(format!(
            "SoundCloud stream auth failed ({})",
            last_status.unwrap_or(401)
        )))
    }

    /// Downloads the audio bytes (progressive MP3 or concatenated HLS fMP4/AAC) of a SoundCloud track
    /// for Groq Whisper Large-v3-Turbo transcription (capped at 24 MB).
    pub async fn download_audio_bytes(
        &self,
        track_id: &str,
    ) -> Result<(Vec<u8>, String, String), ProviderError> {
        let stream = self.fetch_audio_stream(track_id).await?;
        const MAX_BYTES: usize = 24 * 1024 * 1024;

        if !stream.is_hls {
            let bytes = self.http.get(&stream.stream_url).send().await?.bytes().await?;
            let data = if bytes.len() > MAX_BYTES {
                bytes[..MAX_BYTES].to_vec()
            } else {
                bytes.to_vec()
            };
            return Ok((data, "audio.mp3".to_string(), "audio/mpeg".to_string()));
        }

        let m3u8_text = self.http.get(&stream.stream_url).send().await?.text().await?;
        let map_re = Regex::new(r#"#EXT-X-MAP:URI="([^"]+)""#).expect("valid map regex");
        let mut segment_urls: Vec<String> = Vec::new();
        if let Some(caps) = map_re.captures(&m3u8_text) {
            segment_urls.push(caps[1].to_string());
        }
        for line in m3u8_text.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                segment_urls.push(trimmed.to_string());
            }
        }
        if segment_urls.is_empty() {
            return Err(ProviderError::Audio("Empty HLS playlist for Whisper".to_string()));
        }

        let total_segments = segment_urls.len();
        let semaphore = Arc::new(tokio::sync::Semaphore::new(8));
        let mut join_set = tokio::task::JoinSet::new();
        for (idx, seg_url) in segment_urls.into_iter().enumerate() {
            let client = self.http.clone();
            let sem = Arc::clone(&semaphore);
            join_set.spawn(async move {
                let _permit = sem.acquire().await.ok()?;
                for attempt in 0..3 {
                    if let Ok(resp) = client.get(&seg_url).send().await {
                        if resp.status().is_success() {
                            if let Ok(bytes) = resp.bytes().await {
                                if !bytes.is_empty() {
                                    return Some((idx, bytes.to_vec()));
                                }
                            }
                        }
                    }
                    if attempt < 2 {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                    }
                }
                None
            });
        }

        let mut ordered: Vec<(usize, Vec<u8>)> = Vec::new();
        while let Some(res) = join_set.join_next().await {
            if let Ok(Some(item)) = res {
                ordered.push(item);
            }
        }
        if ordered.len() != total_segments {
            return Err(ProviderError::Audio(format!(
                "Incomplete HLS download ({}/{} segments) — skipped to avoid lyric time shift",
                ordered.len(),
                total_segments
            )));
        }
        ordered.sort_by_key(|(idx, _)| *idx);

        let mut combined = Vec::new();
        for (_, chunk) in ordered {
            if combined.len() + chunk.len() > MAX_BYTES {
                break;
            }
            combined.extend_from_slice(&chunk);
        }
        if combined.is_empty() {
            return Err(ProviderError::Audio("Failed to download SoundCloud audio for Whisper".to_string()));
        }

        let is_mp4 = stream.mime_type.contains("mp4");
        let (filename, mime) = if is_mp4 {
            ("audio.mp4".to_string(), "audio/mp4".to_string())
        } else {
            ("audio.mp3".to_string(), "audio/mpeg".to_string())
        };
        Ok((combined, filename, mime))
    }

    pub async fn get_related_tracks(
        &self,
        track_id: &str,
        limit: usize,
    ) -> Result<Vec<Track>, ProviderError> {
        let mut client_id = self.ensure_client_id(false).await?;
        let url = format!(
            "https://api-v2.soundcloud.com/tracks/{}/related",
            track_id
        );
        let limit_str = limit.clamp(1, 20).to_string();

        let mut resp = self
            .http
            .get(&url)
            .query(&[
                ("client_id", client_id.as_str()),
                ("limit", limit_str.as_str()),
            ])
            .send()
            .await?;

        if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
            client_id = self.ensure_client_id(true).await?;
            resp = self
                .http
                .get(&url)
                .query(&[
                    ("client_id", client_id.as_str()),
                    ("limit", limit_str.as_str()),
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
        Ok(Self::filter_streamable_tracks(payload.collection, limit.clamp(1, 20)))
    }

    async fn resolve_url_json(&self, url: &str) -> Result<serde_json::Value, ProviderError> {
        let mut client_id = self.ensure_client_id(false).await?;
        let oauth = self.oauth_token.lock().await.clone();
        let endpoint = "https://api-v2.soundcloud.com/resolve";

        let mut req = self
            .http
            .get(endpoint)
            .query(&[("url", url), ("client_id", client_id.as_str())]);
        if let Some(ref tok) = oauth {
            req = req.header("Authorization", format!("OAuth {}", tok));
        }
        let mut resp = req.send().await?;

        if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
            client_id = self.ensure_client_id(true).await?;
            let mut retry = self
                .http
                .get(endpoint)
                .query(&[("url", url), ("client_id", client_id.as_str())]);
            if let Some(ref tok) = oauth {
                retry = retry.header("Authorization", format!("OAuth {}", tok));
            }
            resp = retry.send().await?;
            // Fallback without OAuth if token expired on a public URL
            if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
                resp = self
                    .http
                    .get(endpoint)
                    .query(&[("url", url), ("client_id", client_id.as_str())])
                    .send()
                    .await?;
            }
        }

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }

        resp.json::<serde_json::Value>()
            .await
            .map_err(ProviderError::from)
    }

    async fn hydrate_track_values(&self, items: &[serde_json::Value]) -> Vec<Track> {
        let client_id = self.ensure_client_id(false).await.unwrap_or_default();
        let ordered_ids: Vec<String> = items
            .iter()
            .filter_map(|v| v.get("id").and_then(|id| id.as_u64()).map(|id| id.to_string()))
            .collect();
        let mut by_id: HashMap<String, Track> = HashMap::new();
        let mut stub_ids = Vec::new();

        for item in items {
            if item.get("title").and_then(|v| v.as_str()).is_some() {
                if let Ok(sc_track) = serde_json::from_value::<ScTrack>(item.clone()) {
                    let mapped = Self::map_sc_track(sc_track);
                    by_id.insert(mapped.id.clone(), mapped);
                    continue;
                }
            }
            if let Some(id) = item.get("id").and_then(|v| v.as_u64()) {
                stub_ids.push(id.to_string());
            }
        }

        if !client_id.is_empty() {
            for chunk in stub_ids.chunks(20) {
                let ids = chunk.join(",");
                if let Ok(batch_resp) = self
                    .http
                    .get("https://api-v2.soundcloud.com/tracks")
                    .query(&[("ids", ids.as_str()), ("client_id", client_id.as_str())])
                    .send()
                    .await
                {
                    if let Ok(raw_items) = batch_resp.json::<Vec<serde_json::Value>>().await {
                        for val in raw_items {
                            if let Ok(sc_track) = serde_json::from_value::<ScTrack>(val) {
                                let mapped = Self::map_sc_track(sc_track);
                                by_id.insert(mapped.id.clone(), mapped);
                            }
                        }
                    }
                }
            }
        }

        ordered_ids
            .into_iter()
            .filter_map(|id| by_id.remove(&id))
            .collect()
    }

    /// Fetches the authenticated user's personalized SoundCloud "Daily Drops" system playlist.
    pub async fn fetch_daily_drops(&self) -> Result<(String, Vec<Track>), ProviderError> {
        let client_id = self.ensure_client_id(false).await?;
        let oauth = self.oauth_token.lock().await.clone().ok_or_else(|| {
            ProviderError::Auth(
                "Cần dán SoundCloud oauth_token trong ⚙️ Settings để tải Daily Drops".to_string(),
            )
        })?;

        let resp = self
            .http
            .get("https://api-v2.soundcloud.com/mixed-selections")
            .query(&[("client_id", client_id.as_str()), ("limit", "10")])
            .header("Authorization", format!("OAuth {}", oauth))
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let message = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Api { status, message });
        }

        let root: serde_json::Value = resp.json().await?;
        let selections = root
            .get("collection")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        for sel in &selections {
            if let Some(items) = sel
                .get("items")
                .and_then(|i| i.get("collection"))
                .and_then(|c| c.as_array())
            {
                for item in items {
                    let urn = item.get("urn").and_then(|v| v.as_str()).unwrap_or("");
                    let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("");
                    let is_daily = urn.contains("new-for-you")
                        || title.to_lowercase().contains("daily drops");
                    if is_daily {
                        let raw_tracks = item
                            .get("tracks")
                            .and_then(|v| v.as_array())
                            .cloned()
                            .unwrap_or_default();
                        let tracks = self.hydrate_track_values(&raw_tracks).await;
                        if !tracks.is_empty() {
                            let name = if title.trim().is_empty() {
                                "Daily Drops".to_string()
                            } else {
                                title.trim().to_string()
                            };
                            return Ok((name, tracks));
                        }
                    }
                }
            }
        }

        Err(ProviderError::Api {
            status: 404,
            message: "Không tìm thấy Daily Drops (kiểm tra lại oauth_token SoundCloud trong ⚙️)"
                .to_string(),
        })
    }

    pub async fn resolve_track_url(&self, url: &str) -> Result<Track, ProviderError> {
        let trimmed = url.trim();
        let val = self.resolve_url_json(trimmed).await?;
        let kind = val.get("kind").and_then(|v| v.as_str()).unwrap_or("");

        match kind {
            "track" => {
                let sc_track: ScTrack =
                    serde_json::from_value(val).map_err(|e| ProviderError::Api {
                        status: 500,
                        message: format!("Failed to parse SoundCloud track: {}", e),
                    })?;
                Ok(Self::map_sc_track(sc_track))
            }
            "playlist" => {
                let playlist_id = val
                    .get("id")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| ProviderError::Api {
                        status: 500,
                        message: "SoundCloud playlist missing id".to_string(),
                    })?;
                let tracks = self.get_playlist_tracks(&playlist_id.to_string()).await?;
                tracks.into_iter().next().ok_or_else(|| ProviderError::Api {
                    status: 404,
                    message: "SoundCloud playlist has no playable tracks".to_string(),
                })
            }
            other => Err(ProviderError::Api {
                status: 400,
                message: format!("Unsupported SoundCloud URL kind: {}", other),
            }),
        }
    }

    pub async fn import_playlist_from_url(
        &self,
        url: &str,
    ) -> Result<(String, Vec<Track>), ProviderError> {
        let trimmed = url.trim();

        if trimmed.contains("soundcloud.com") {
            let val = self.resolve_url_json(trimmed).await?;
            let kind = val.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            return match kind {
                "playlist" => {
                    let playlist_id = val
                        .get("id")
                        .and_then(|v| v.as_u64())
                        .ok_or_else(|| ProviderError::Api {
                            status: 500,
                            message: "SoundCloud playlist missing id".to_string(),
                        })?;
                    let title = val
                        .get("title")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "SoundCloud Playlist".to_string());
                    let tracks = self.get_playlist_tracks(&playlist_id.to_string()).await?;
                    if tracks.is_empty() {
                        return Err(ProviderError::Api {
                            status: 404,
                            message: "SoundCloud playlist has no playable tracks".to_string(),
                        });
                    }
                    Ok((title, tracks))
                }
                "system-playlist" => {
                    let title = val
                        .get("title")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "Daily Drops".to_string());
                    let raw_tracks = val
                        .get("tracks")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let tracks = self.hydrate_track_values(&raw_tracks).await;
                    if tracks.is_empty() {
                        return Err(ProviderError::Api {
                            status: 404,
                            message: "SoundCloud system playlist has no playable tracks".to_string(),
                        });
                    }
                    Ok((title, tracks))
                }
                "track" => {
                    let sc_track: ScTrack =
                        serde_json::from_value(val).map_err(|e| ProviderError::Api {
                            status: 500,
                            message: format!("Failed to parse SoundCloud track: {}", e),
                        })?;
                    let track = Self::map_sc_track(sc_track);
                    Ok((track.title.clone(), vec![track]))
                }
                other => Err(ProviderError::Api {
                    status: 400,
                    message: format!("Unsupported SoundCloud URL kind: {}", other),
                }),
            };
        }

        if trimmed.contains("open.spotify.com/playlist/") {
            let id_re = Regex::new(r#"open\.spotify\.com/playlist/([A-Za-z0-9]+)"#)
                .expect("valid spotify playlist regex");
            let playlist_id = id_re
                .captures(trimmed)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().to_string())
                .ok_or_else(|| ProviderError::Api {
                    status: 400,
                    message: "Invalid Spotify playlist URL".to_string(),
                })?;

            let embed_url = format!("https://open.spotify.com/embed/playlist/{}", playlist_id);
            let resp = self.http.get(&embed_url).send().await?;
            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let message = resp.text().await.unwrap_or_default();
                return Err(ProviderError::Api { status, message });
            }

            let html = resp.text().await?;
            let next_re = Regex::new(r#"(?s)<script[^>]*id=["']__NEXT_DATA__["'][^>]*>(.*?)</script>"#)
                .expect("valid next data regex");
            let json_str = next_re
                .captures(&html)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str())
                .ok_or_else(|| ProviderError::Api {
                    status: 500,
                    message: "Unable to locate Spotify embed playlist metadata".to_string(),
                })?;

            let root: serde_json::Value =
                serde_json::from_str(json_str).map_err(|e| ProviderError::Api {
                    status: 500,
                    message: format!("Failed to parse Spotify embed JSON: {}", e),
                })?;

            let entity = root
                .pointer("/props/pageProps/state/data/entity")
                .ok_or_else(|| ProviderError::Api {
                    status: 404,
                    message: "Spotify playlist not found or private".to_string(),
                })?;

            let playlist_name = entity
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Spotify Playlist".to_string());

            let playlist_cover = entity
                .pointer("/coverArt/sources/0/url")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            let track_list = entity
                .get("trackList")
                .and_then(|v| v.as_array())
                .ok_or_else(|| ProviderError::Api {
                    status: 404,
                    message: "Spotify playlist contains no tracks".to_string(),
                })?;

            let mut tracks = Vec::with_capacity(track_list.len());
            for (idx, item) in track_list.iter().enumerate() {
                let title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                if title.is_empty() {
                    continue;
                }
                let artist = item
                    .get("subtitle")
                    .and_then(|v| v.as_str())
                    .map(|s| s.replace('\u{00a0}', " ").trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Unknown Artist".to_string());
                let duration_ms = item.get("duration").and_then(|v| v.as_u64()).unwrap_or(0);
                let uri_id = item
                    .get("uri")
                    .and_then(|v| v.as_str())
                    .and_then(|u| u.rsplit(':').next())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());
                let external_url = uri_id
                    .as_ref()
                    .map(|tid| format!("https://open.spotify.com/track/{}", tid));
                let id = uri_id.unwrap_or_else(|| format!("sp-embed-{}-{}", playlist_id, idx));

                tracks.push(Track {
                    id,
                    source: MusicSource::Spotify,
                    title,
                    artist,
                    album: Some(playlist_name.clone()),
                    duration_ms,
                    cover_url: playlist_cover.clone(),
                    isrc: None,
                    stream_url: None,
                    external_url,
                });
            }

            if tracks.is_empty() {
                return Err(ProviderError::Api {
                    status: 404,
                    message: "Spotify playlist contains no playable tracks".to_string(),
                });
            }

            return Ok((playlist_name, tracks));
        }

        Err(ProviderError::Api {
            status: 400,
            message: "Unsupported URL. Paste a SoundCloud or open.spotify.com/playlist URL."
                .to_string(),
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

        for chunk in stub_ids.chunks(20) {
            let ids = chunk.join(",");
            if let Ok(batch_resp) = self
                .http
                .get("https://api-v2.soundcloud.com/tracks")
                .query(&[("ids", ids.as_str()), ("client_id", client_id.as_str())])
                .send()
                .await
            {
                if let Ok(raw_items) = batch_resp.json::<Vec<serde_json::Value>>().await {
                    for val in raw_items {
                        if let Ok(sc_track) = serde_json::from_value::<ScTrack>(val) {
                            resolved_tracks.push(Self::map_sc_track(sc_track));
                        }
                    }
                }
            }
        }

        Ok(resolved_tracks)
    }

    async fn search_tracks(&self, query: &str, limit: usize) -> Result<Vec<Track>, ProviderError> {
        let mut client_id = self.ensure_client_id(false).await?;
        let fetch_limit = (limit.saturating_mul(2)).clamp(10, 20).to_string();
        let mut resp = self
            .http
            .get("https://api-v2.soundcloud.com/search/tracks")
            .query(&[
                ("q", query),
                ("client_id", client_id.as_str()),
                ("limit", fetch_limit.as_str()),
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
                    ("limit", fetch_limit.as_str()),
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
        Ok(Self::filter_streamable_tracks(payload.collection, limit.min(20)))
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
    policy: Option<String>,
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

#[derive(Clone, Deserialize)]
struct ScTranscoding {
    url: String,
    format: ScFormat,
    snipped: Option<bool>,
}

#[derive(Clone, Deserialize)]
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
