use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;

use crate::ipc::{LyricLine, SyncedLyrics};
use crate::sync::matcher::normalize_title;

/// Free, keyless synced lyrics client backed by LRCLIB (https://lrclib.net) with in-memory cache.
pub struct LyricsClient {
    http: Client,
    cache: Arc<Mutex<HashMap<String, SyncedLyrics>>>,
}

impl LyricsClient {
    pub fn new() -> Self {
        Self {
            http: Client::builder()
                .user_agent("DynamicIslandMusic/0.1.0 (https://github.com/dynamic-island-music)")
                .build()
                .expect("Failed to build lyrics HTTP client"),
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn fetch_lyrics(
        &self,
        title: &str,
        artist: &str,
        duration_ms: u64,
    ) -> Result<SyncedLyrics, String> {
        let clean_title = normalize_title(title);
        let key = format!("{}::{}", artist.to_lowercase(), clean_title);

        if let Some(cached) = self.cache.lock().await.get(&key).cloned() {
            return Ok(cached);
        }

        let duration_sec = (duration_ms / 1000).to_string();
        let resp = self
            .http
            .get("https://lrclib.net/api/get")
            .query(&[
                ("track_name", clean_title.as_str()),
                ("artist_name", artist),
                ("duration", duration_sec.as_str()),
            ])
            .send()
            .await
            .map_err(|e| format!("LRCLIB request failed: {}", e))?;

        let result = if resp.status().is_success() {
            let payload: LrcLibResponse = resp
                .json()
                .await
                .map_err(|e| format!("LRCLIB decode failed: {}", e))?;
            if let Some(synced) = payload.synced_lyrics {
                let lines = parse_lrc(&synced);
                SyncedLyrics {
                    track_key: key.clone(),
                    synced: !lines.is_empty(),
                    lines,
                    plain_lyrics: payload.plain_lyrics,
                }
            } else {
                SyncedLyrics {
                    track_key: key.clone(),
                    lines: Vec::new(),
                    plain_lyrics: payload.plain_lyrics,
                    synced: false,
                }
            }
        } else {
            SyncedLyrics {
                track_key: key.clone(),
                lines: Vec::new(),
                plain_lyrics: None,
                synced: false,
            }
        };

        self.cache.lock().await.insert(key, result.clone());
        Ok(result)
    }
}

/// Parses standard `[mm:ss.xx] line` LRC timestamps into sorted `LyricLine` items.
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    static LINE_RE: OnceLock<Regex> = OnceLock::new();
    let re = LINE_RE.get_or_init(|| {
        Regex::new(r"^\[(\d{1,2}):(\d{2})(?:\.(\d{1,3}))?\]\s*(.*)$").expect("valid LRC regex")
    });

    let mut lines = Vec::new();
    for raw in lrc.lines() {
        let trimmed = raw.trim();
        if let Some(caps) = re.captures(trimmed) {
            let mins: u64 = caps[1].parse().unwrap_or(0);
            let secs: u64 = caps[2].parse().unwrap_or(0);
            let frac_ms: u64 = caps
                .get(3)
                .map(|m| {
                    let s = m.as_str();
                    match s.len() {
                        1 => s.parse::<u64>().unwrap_or(0) * 100,
                        2 => s.parse::<u64>().unwrap_or(0) * 10,
                        _ => s[..3].parse::<u64>().unwrap_or(0),
                    }
                })
                .unwrap_or(0);
            let text = caps[4].trim().to_string();
            if !text.is_empty() {
                lines.push(LyricLine {
                    time_ms: mins * 60_000 + secs * 1_000 + frac_ms,
                    text,
                });
            }
        }
    }
    lines.sort_by_key(|l| l.time_ms);
    lines
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibResponse {
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}
