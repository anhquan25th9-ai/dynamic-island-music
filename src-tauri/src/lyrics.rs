use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;

use crate::ipc::{LyricLine, SyncedLyrics};
use crate::sync::matcher::normalize_title;

/// Free, keyless synced lyrics client backed by LRCLIB (https://lrclib.net) with in-memory cache.
/// Supports both exact `/api/get` lookup and smart `/api/search` fallback for SoundCloud titles
/// formatted as `"Artist - Track Name"` or uploaded by third-party channels.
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

        // 1. Exact lookup via /api/get
        let duration_sec = (duration_ms / 1000).to_string();
        if let Ok(resp) = self
            .http
            .get("https://lrclib.net/api/get")
            .query(&[
                ("track_name", clean_title.as_str()),
                ("artist_name", artist),
                ("duration", duration_sec.as_str()),
            ])
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(payload) = resp.json::<LrcLibResponse>().await {
                    let parsed = build_lyrics_result(&key, payload);
                    if parsed.synced || parsed.plain_lyrics.is_some() {
                        self.cache.lock().await.insert(key, parsed.clone());
                        return Ok(parsed);
                    }
                }
            }
        }

        // 2. Smart fallback via /api/search (handles SoundCloud "Artist - Title" & remix names)
        let search_queries = build_search_queries(title, artist, &clean_title);
        for query in search_queries {
            if let Ok(resp) = self
                .http
                .get("https://lrclib.net/api/search")
                .query(&[("q", query.as_str())])
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(candidates) = resp.json::<Vec<LrcLibResponse>>().await {
                        if let Some(best) = pick_best_candidate(candidates, duration_ms) {
                            let parsed = build_lyrics_result(&key, best);
                            if parsed.synced || parsed.plain_lyrics.is_some() {
                                self.cache.lock().await.insert(key, parsed.clone());
                                return Ok(parsed);
                            }
                        }
                    }
                }
            }
        }

        let empty = SyncedLyrics {
            track_key: key.clone(),
            lines: Vec::new(),
            plain_lyrics: None,
            synced: false,
        };
        self.cache.lock().await.insert(key, empty.clone());
        Ok(empty)
    }
}

fn build_search_queries(raw_title: &str, artist: &str, clean_title: &str) -> Vec<String> {
    let mut queries = Vec::new();
    // If title looks like "Artist - Song" or "Song - Artist", try just the cleaned title first
    if raw_title.contains(" - ") || raw_title.contains(" – ") || raw_title.contains('|') {
        let primary_part = raw_title
            .split('|')
            .next()
            .unwrap_or(raw_title)
            .trim();
        let cleaned_primary = normalize_title(primary_part);
        if !cleaned_primary.is_empty() {
            queries.push(cleaned_primary);
        }
        // Also try right-hand side after " - " in case it's "Artist - Track"
        if let Some((_, rhs)) = primary_part.split_once(" - ").or_else(|| primary_part.split_once(" – ")) {
            let rhs_clean = normalize_title(rhs);
            if !rhs_clean.is_empty() && !queries.contains(&rhs_clean) {
                queries.push(rhs_clean);
            }
        }
    }

    let with_artist = format!("{} {}", clean_title, artist).trim().to_string();
    if !with_artist.is_empty() && !queries.contains(&with_artist) {
        queries.push(with_artist);
    }
    if !clean_title.is_empty() && !queries.contains(&clean_title.to_string()) {
        queries.push(clean_title.to_string());
    }
    queries
}

fn pick_best_candidate(
    candidates: Vec<LrcLibResponse>,
    target_duration_ms: u64,
) -> Option<LrcLibResponse> {
    let target_sec = (target_duration_ms / 1000) as f64;
    candidates.into_iter().min_by_key(|c| {
        let has_synced = c
            .synced_lyrics
            .as_ref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        let synced_penalty = if has_synced { 0i64 } else { 10_000i64 };
        let dur_diff = match c.duration {
            Some(d) if target_sec > 0.0 => (d - target_sec).abs() as i64,
            _ => 30,
        };
        synced_penalty + dur_diff
    })
}

fn build_lyrics_result(key: &str, payload: LrcLibResponse) -> SyncedLyrics {
    if let Some(synced) = payload.synced_lyrics {
        let lines = parse_lrc(&synced);
        SyncedLyrics {
            track_key: key.to_string(),
            synced: !lines.is_empty(),
            lines,
            plain_lyrics: payload.plain_lyrics,
        }
    } else {
        SyncedLyrics {
            track_key: key.to_string(),
            lines: Vec::new(),
            plain_lyrics: payload.plain_lyrics,
            synced: false,
        }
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
    duration: Option<f64>,
}
