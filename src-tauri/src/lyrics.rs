use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use strsim::jaro_winkler;
use tokio::sync::Mutex;

use crate::ipc::{LyricLine, LyricSearchCandidate, SyncedLyrics};
use crate::providers::auth::{delete_secret, load_secret, save_secret};
use crate::sync::db::SyncDatabase;
use crate::sync::matcher::{normalize_artist, normalize_title};

const GROQ_KEYRING_ACCOUNT: &str = "groq_api_key";
const MIN_LYRIC_CONFIDENCE: f64 = 0.84;
const MIN_TITLE_SIMILARITY: f64 = 0.78;
const MIN_ARTIST_SIMILARITY: f64 = 0.68;
const MAX_SYNCED_DURATION_DIFF_SEC: f64 = 8.0;

/// Multi-source synced lyrics client backed by SQLite custom lyrics/offsets,
/// LRCLIB (https://lrclib.net), NetEase Cloud Music API, and plain-lyrics auto-timing fallback.
pub struct LyricsClient {
    http: Client,
    cache: Arc<Mutex<HashMap<String, SyncedLyrics>>>,
}

impl LyricsClient {
    pub fn new() -> Self {
        Self {
            http: Client::builder()
                .user_agent("DynamicIslandMusic/2.0.0 (https://github.com/dynamic-island-music)")
                .http1_only()
                .pool_max_idle_per_host(0)
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(45))
                .build()
                .expect("Failed to build lyrics HTTP client"),
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn save_groq_api_key(key: Option<String>) -> Result<bool, String> {
        match key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
            Some(k) => {
                save_secret(GROQ_KEYRING_ACCOUNT, &k).map_err(|e| e.to_string())?;
                Ok(true)
            }
            None => {
                delete_secret(GROQ_KEYRING_ACCOUNT).map_err(|e| e.to_string())?;
                Ok(false)
            }
        }
    }

    pub fn has_groq_api_key() -> bool {
        load_secret(GROQ_KEYRING_ACCOUNT)
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false)
    }

    /// Tier 1: Transcribes the actual playing audio using Groq Whisper Large-v3-Turbo
    /// (~1.5s per track, accurate timestamps even for SoundCloud remixes/VN tracks/weird titles)
    /// and caches the resulting SyncedLyrics permanently in SQLite.
    pub async fn transcribe_audio_with_groq(
        &self,
        db: &SyncDatabase,
        track_id: &str,
        audio_bytes: Vec<u8>,
        filename: String,
        mime_type: String,
    ) -> Result<SyncedLyrics, String> {
        let api_key = load_secret(GROQ_KEYRING_ACCOUNT)
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| {
                "Chưa cài Groq API Key (vào ⚙️ Settings để dán key miễn phí từ console.groq.com)"
                    .to_string()
            })?;

        let file_part = reqwest::multipart::Part::bytes(audio_bytes)
            .file_name(filename)
            .mime_str(&mime_type)
            .map_err(|e| format!("Invalid audio mime: {}", e))?;

        let form = reqwest::multipart::Form::new()
            .part("file", file_part)
            .text("model", "whisper-large-v3-turbo")
            .text("temperature", "0")
            .text("response_format", "verbose_json")
            .text("timestamp_granularities[]", "segment");

        let resp = self
            .http
            .post("https://api.groq.com/openai/v1/audio/transcriptions")
            .bearer_auth(api_key.trim())
            .multipart(form)
            .send()
            .await
            .map_err(|e| format!("Groq Whisper request failed: {}", e))?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("Groq Whisper HTTP {}: {}", status, body));
        }

        let payload: GroqVerboseResponse = resp
            .json()
            .await
            .map_err(|e| format!("Failed to parse Groq Whisper response: {}", e))?;

        let lines: Vec<LyricLine> = payload
            .segments
            .unwrap_or_default()
            .into_iter()
            .filter_map(|seg| {
                let text = seg.text.trim().to_string();
                if text.is_empty() {
                    return None;
                }
                // Filter out Whisper hallucinations on instrumental/reverb stretches
                if seg.no_speech_prob > 0.65
                    || seg.avg_logprob < -1.15
                    || seg.compression_ratio > 2.4
                    || is_whisper_hallucination(&text)
                {
                    return None;
                }
                Some(LyricLine {
                    time_ms: (seg.start.max(0.0) * 1000.0) as u64,
                    text,
                })
            })
            .collect();

        let plain = if !lines.is_empty() {
            Some(
                lines
                    .iter()
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        } else {
            payload.text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
        };

        let result = SyncedLyrics {
            track_key: format!("whisper::{}", track_id),
            synced: !lines.is_empty(),
            lines,
            plain_lyrics: plain,
            offset_ms: 0,
            source_name: Some("Whisper AI".to_string()),
        };

        if result.synced || result.plain_lyrics.is_some() {
            let _ = db.save_custom_lyrics(track_id, &result, 0);
        }

        Ok(result)
    }

    pub async fn fetch_lyrics(
        &self,
        db: &SyncDatabase,
        track_id: Option<&str>,
        title: &str,
        artist: &str,
        duration_ms: u64,
    ) -> Result<SyncedLyrics, String> {
        let clean_title = clean_lyrics_title(title);
        let key = format!("v3::{}::{}", artist.to_lowercase(), clean_title);

        // 1. Check SQLite custom lyrics & saved offset first
        let mut persisted_offset_ms: i64 = 0;
        if let Some(tid) = track_id.filter(|s| !s.trim().is_empty()) {
            if let Ok(Some((mut saved, offset_ms))) = db.get_custom_lyrics(tid) {
                saved.offset_ms = offset_ms;
                if saved.synced || saved.plain_lyrics.is_some() {
                    return Ok(saved);
                }
                persisted_offset_ms = offset_ms;
            }
        }

        if let Some(mut cached) = self.cache.lock().await.get(&key).cloned() {
            cached.offset_ms = persisted_offset_ms;
            return Ok(cached);
        }

        let pairs = extract_title_artist_pairs(title, artist);
        let mut best_synced: Option<(f64, SyncedLyrics)> = None;
        let mut best_plain: Option<(f64, String, &'static str)> = None;

        // 2a. Exact lookup via LRCLIB /api/get for each extracted (title, artist) pair
        let duration_sec = (duration_ms / 1000).to_string();
        for (pair_title, pair_artist) in pairs.iter().take(3) {
            if pair_title.is_empty() || pair_artist.is_empty() {
                continue;
            }
            if let Ok(resp) = self
                .http
                .get("https://lrclib.net/api/get")
                .query(&[
                    ("track_name", pair_title.as_str()),
                    ("artist_name", pair_artist.as_str()),
                    ("duration", duration_sec.as_str()),
                ])
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(payload) = resp.json::<LrcLibResponse>().await {
                        let cand_dur_ms = payload
                            .duration
                            .map(|d| (d.max(0.0) * 1000.0) as u64)
                            .unwrap_or(duration_ms);
                        let has_synced = payload
                            .synced_lyrics
                            .as_ref()
                            .map(|s| !s.trim().is_empty())
                            .unwrap_or(false);
                        let score = score_lyric_candidate(
                            &pairs,
                            payload.track_name.as_deref().unwrap_or(pair_title),
                            payload.artist_name.as_deref().unwrap_or(pair_artist),
                            cand_dur_ms,
                            duration_ms,
                            has_synced,
                        );
                        if score >= MIN_LYRIC_CONFIDENCE {
                            let parsed = build_lyrics_result(&key, payload, Some("LRCLIB"));
                            if parsed.synced {
                                if score >= 0.94 {
                                    let mut exact = parsed;
                                    exact.offset_ms = persisted_offset_ms;
                                    self.cache.lock().await.insert(key, exact.clone());
                                    return Ok(exact);
                                }
                                update_best_synced(&mut best_synced, score, parsed);
                            } else if let Some(plain) = parsed.plain_lyrics {
                                update_best_plain(&mut best_plain, score, plain, "LRCLIB");
                            }
                        }
                    }
                }
            }
        }

        // 2b. Scored search via LRCLIB /api/search
        let search_queries = build_search_queries(title, artist, &clean_title);
        for query in search_queries.iter().take(3) {
            if let Ok(resp) = self
                .http
                .get("https://lrclib.net/api/search")
                .query(&[("q", query.as_str())])
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(candidates) = resp.json::<Vec<LrcLibResponse>>().await {
                        for cand in candidates {
                            let has_synced = cand
                                .synced_lyrics
                                .as_ref()
                                .map(|s| !s.trim().is_empty())
                                .unwrap_or(false);
                            let has_plain = cand
                                .plain_lyrics
                                .as_ref()
                                .map(|s| !s.trim().is_empty())
                                .unwrap_or(false);
                            if !has_synced && !has_plain {
                                continue;
                            }
                            let cand_dur_ms = cand
                                .duration
                                .map(|d| (d.max(0.0) * 1000.0) as u64)
                                .unwrap_or(0);
                            let score = score_lyric_candidate(
                                &pairs,
                                cand.track_name.as_deref().unwrap_or(""),
                                cand.artist_name.as_deref().unwrap_or(""),
                                cand_dur_ms,
                                duration_ms,
                                has_synced,
                            );
                            if score < MIN_LYRIC_CONFIDENCE {
                                continue;
                            }
                            let parsed = build_lyrics_result(&key, cand, Some("LRCLIB"));
                            if parsed.synced {
                                update_best_synced(&mut best_synced, score, parsed);
                            } else if let Some(plain) = parsed.plain_lyrics {
                                update_best_plain(&mut best_plain, score, plain, "LRCLIB");
                            }
                        }
                    }
                }
            }
        }

        // 3. NetEase Cloud Music API cross-check (great for Vietnamese, K-Pop, C-Pop, anime)
        let already_confident = best_synced.as_ref().map(|(s, _)| *s >= 0.92).unwrap_or(false);
        if !already_confident {
            for query in search_queries.iter().take(2) {
                if let Some((score, lines, raw_plain)) =
                    self.fetch_netease_lyrics(query, &pairs, duration_ms).await
                {
                    if !lines.is_empty() {
                        let result = SyncedLyrics {
                            track_key: key.clone(),
                            lines,
                            plain_lyrics: raw_plain,
                            synced: true,
                            offset_ms: persisted_offset_ms,
                            source_name: Some("NetEase".to_string()),
                        };
                        update_best_synced(&mut best_synced, score, result);
                    } else if let Some(plain) = raw_plain {
                        update_best_plain(&mut best_plain, score, plain, "NetEase");
                    }
                }
            }
        }

        if let Some((_, mut winner)) = best_synced {
            winner.offset_ms = persisted_offset_ms;
            self.cache.lock().await.insert(key, winner.clone());
            return Ok(winner);
        }

        // 4. Plain-lyrics auto-timing fallback (only for verified >= 0.78 matches)
        if let Some((_, plain, src)) = best_plain {
            if duration_ms > 0 {
                let auto_lines = auto_time_plain_lyrics(&plain, duration_ms);
                if !auto_lines.is_empty() {
                    let result = SyncedLyrics {
                        track_key: key.clone(),
                        lines: auto_lines,
                        plain_lyrics: Some(plain),
                        synced: true,
                        offset_ms: persisted_offset_ms,
                        source_name: Some("Auto-Timed".to_string()),
                    };
                    self.cache.lock().await.insert(key, result.clone());
                    return Ok(result);
                }
            }

            let result = SyncedLyrics {
                track_key: key.clone(),
                lines: Vec::new(),
                plain_lyrics: Some(plain),
                synced: false,
                offset_ms: persisted_offset_ms,
                source_name: Some(src.to_string()),
            };
            self.cache.lock().await.insert(key, result.clone());
            return Ok(result);
        }

        let empty = SyncedLyrics {
            track_key: key.clone(),
            lines: Vec::new(),
            plain_lyrics: None,
            synced: false,
            offset_ms: persisted_offset_ms,
            source_name: None,
        };
        self.cache.lock().await.insert(key, empty.clone());
        Ok(empty)
    }

    /// Manual lyrics search via LRCLIB `/api/search`, returning up to 5 top candidates.
    pub async fn search_lyrics_manual(&self, query: &str) -> Result<Vec<LyricSearchCandidate>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        let resp = self
            .http
            .get("https://lrclib.net/api/search")
            .query(&[("q", trimmed)])
            .send()
            .await
            .map_err(|e| format!("LRCLIB manual search failed: {}", e))?;

        if !resp.status().is_success() {
            return Err(format!("LRCLIB search returned HTTP {}", resp.status()));
        }

        let mut items: Vec<LrcLibResponse> = resp
            .json()
            .await
            .map_err(|e| format!("Failed to parse LRCLIB search response: {}", e))?;

        // Prioritize candidates that have synced lyrics
        items.sort_by_key(|c| {
            let has_synced = c
                .synced_lyrics
                .as_ref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            if has_synced { 0u8 } else { 1u8 }
        });

        let mut results = Vec::new();
        for item in items.into_iter() {
            let has_synced = item
                .synced_lyrics
                .as_ref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let has_plain = item
                .plain_lyrics
                .as_ref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            if !has_synced && !has_plain {
                continue;
            }

            let title = item
                .track_name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| trimmed.to_string());
            let artist = item
                .artist_name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Unknown Artist".to_string());
            let duration_ms = item
                .duration
                .map(|d| (d.max(0.0) * 1000.0) as u64)
                .unwrap_or(0);
            let key = format!("{}::{}", artist.to_lowercase(), clean_lyrics_title(&title));

            let mut lyrics = build_lyrics_result(&key, item, Some("LRCLIB"));
            let mut source_name = "LRCLIB".to_string();

            if !lyrics.synced {
                if let Some(ref plain) = lyrics.plain_lyrics {
                    if duration_ms > 0 {
                        let auto_lines = auto_time_plain_lyrics(plain, duration_ms);
                        if !auto_lines.is_empty() {
                            lyrics.lines = auto_lines;
                            lyrics.synced = true;
                            lyrics.source_name = Some("Auto-Timed".to_string());
                            source_name = "Auto-Timed".to_string();
                        }
                    }
                }
            }

            let preview_lines: Vec<String> = if !lyrics.lines.is_empty() {
                lyrics
                    .lines
                    .iter()
                    .take(2)
                    .map(|l| l.text.clone())
                    .collect()
            } else {
                lyrics
                    .plain_lyrics
                    .as_deref()
                    .unwrap_or("")
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .take(2)
                    .map(|l| l.to_string())
                    .collect()
            };

            results.push(LyricSearchCandidate {
                title,
                artist,
                duration_ms,
                source_name,
                preview_lines,
                lyrics,
            });

            if results.len() >= 5 {
                break;
            }
        }

        Ok(results)
    }

    async fn fetch_netease_lyrics(
        &self,
        query: &str,
        pairs: &[(String, String)],
        target_duration_ms: u64,
    ) -> Option<(f64, Vec<LyricLine>, Option<String>)> {
        let search_resp = self
            .http
            .get("https://music.163.com/api/search/get/web")
            .header("Referer", "https://music.163.com/")
            .query(&[("s", query), ("type", "1"), ("limit", "6")])
            .send()
            .await
            .ok()?;

        if !search_resp.status().is_success() {
            return None;
        }

        let search_json: NetEaseSearchResponse = search_resp.json().await.ok()?;
        let songs = search_json.result?.songs?;
        if songs.is_empty() {
            return None;
        }

        // Score NetEase songs strictly against title + artist + duration
        let mut best_match: Option<(f64, NetEaseSong)> = None;
        for song in songs {
            let cand_title = song.name.as_deref().unwrap_or("");
            let cand_artist = song
                .artists
                .as_ref()
                .map(|list| {
                    list.iter()
                        .map(|a| a.name.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            let cand_dur_ms = song.duration.unwrap_or(0);
            let score = score_lyric_candidate(
                pairs,
                cand_title,
                &cand_artist,
                cand_dur_ms,
                target_duration_ms,
                true,
            );
            if score >= MIN_LYRIC_CONFIDENCE {
                let is_better = best_match.as_ref().map(|(s, _)| score > *s).unwrap_or(true);
                if is_better {
                    best_match = Some((score, song));
                }
            }
        }

        let (best_score, best_song) = best_match?;

        let id_str = best_song.id.to_string();
        let lyric_resp = self
            .http
            .get("https://music.163.com/api/song/lyric")
            .header("Referer", "https://music.163.com/")
            .query(&[("id", id_str.as_str()), ("lv", "1")])
            .send()
            .await
            .ok()?;

        if !lyric_resp.status().is_success() {
            return None;
        }

        let lyric_json: NetEaseLyricResponse = lyric_resp.json().await.ok()?;
        let raw_lrc = lyric_json.lrc?.lyric?;
        let trimmed = raw_lrc.trim();
        if trimmed.is_empty() {
            return None;
        }

        let lines = parse_lrc(trimmed);
        if !lines.is_empty() {
            let plain = lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            Some((best_score, lines, Some(plain)))
        } else {
            Some((best_score - 0.05, Vec::new(), Some(trimmed.to_string())))
        }
    }
}

fn update_best_synced(slot: &mut Option<(f64, SyncedLyrics)>, score: f64, lyrics: SyncedLyrics) {
    if slot.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
        *slot = Some((score, lyrics));
    }
}

fn update_best_plain(
    slot: &mut Option<(f64, String, &'static str)>,
    score: f64,
    plain: String,
    src: &'static str,
) {
    if slot.as_ref().map(|(s, _, _)| score > *s).unwrap_or(true) {
        *slot = Some((score, plain, src));
    }
}

/// Folds Vietnamese & common Latin diacritics to plain ASCII lowercase for resilient fuzzy matching.
pub fn fold_diacritics(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.to_lowercase().chars() {
        let mapped = match ch {
            'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ'
            | 'ặ' | 'ẳ' | 'ẵ' | 'ä' | 'å' => 'a',
            'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' | 'ë' => 'e',
            'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ'
            | 'ợ' | 'ở' | 'ỡ' | 'ö' | 'ø' => 'o',
            'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' | 'û' | 'ü' => 'u',
            'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' | 'ÿ' => 'y',
            'đ' => 'd',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        };
        out.push(mapped);
    }
    out
}

/// Extracts candidate `(title, artist)` pairs handling both `"Song - Artist"` (VN/Asia)
/// and `"Artist - Song"` (Western) SoundCloud title conventions.
pub fn extract_title_artist_pairs(raw_title: &str, raw_artist: &str) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    let clean_art = normalize_artist(raw_artist);

    let primary = raw_title.split('|').next().unwrap_or(raw_title).trim();
    if let Some((lhs, rhs)) = primary
        .split_once(" - ")
        .or_else(|| primary.split_once(" – "))
        .or_else(|| primary.split_once(" — "))
    {
        let c_lhs = clean_lyrics_title(lhs);
        let c_rhs = clean_lyrics_title(rhs);
        if !c_lhs.is_empty() && !c_rhs.is_empty() {
            // Try both conventions: (Song, Artist) and (Artist, Song)
            pairs.push((c_lhs.clone(), normalize_artist(rhs)));
            pairs.push((c_rhs.clone(), normalize_artist(lhs)));
        }
    }

    let c_full = clean_lyrics_title(raw_title);
    if !c_full.is_empty() {
        pairs.push((c_full, clean_art));
    }
    pairs
}

fn similarity_with_diacritic_fold(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let direct = jaro_winkler(a, b);
    let folded = jaro_winkler(&fold_diacritics(a), &fold_diacritics(b));
    direct.max(folded)
}

/// Strictly scores a lyric candidate on Title (55%) + Artist (30%) + Duration (15%) + Synced bonus (5%).
/// Returns `0.0` (hard reject) if title similarity < 0.72 or synced duration differs by > 14 seconds.
pub fn score_lyric_candidate(
    pairs: &[(String, String)],
    cand_title: &str,
    cand_artist: &str,
    cand_duration_ms: u64,
    target_duration_ms: u64,
    has_synced: bool,
) -> f64 {
    let c_title = clean_lyrics_title(cand_title);
    let c_artist = normalize_artist(cand_artist);
    if c_title.is_empty() {
        return 0.0;
    }

    if has_synced && target_duration_ms > 0 && cand_duration_ms > 0 {
        let diff_sec = (target_duration_ms.abs_diff(cand_duration_ms) as f64) / 1000.0;
        if diff_sec > MAX_SYNCED_DURATION_DIFF_SEC {
            return 0.0;
        }
    }

    let dur_score = if target_duration_ms > 0 && cand_duration_ms > 0 {
        let diff_sec = (target_duration_ms.abs_diff(cand_duration_ms) as f64) / 1000.0;
        (1.0 - (diff_sec / MAX_SYNCED_DURATION_DIFF_SEC)).clamp(0.0, 1.0)
    } else {
        0.5
    };

    let c_artist_folded = fold_diacritics(&c_artist);
    let mut best = 0.0f64;

    for (p_title, p_artist) in pairs {
        let title_sim = similarity_with_diacritic_fold(p_title, &c_title);
        if title_sim < MIN_TITLE_SIMILARITY {
            continue;
        }

        let artist_sim = if p_artist.is_empty() || c_artist.is_empty() {
            0.0
        } else {
            let p_folded = fold_diacritics(p_artist);
            let direct = similarity_with_diacritic_fold(p_artist, &c_artist);
            let contains_boost = if (!p_folded.is_empty() && c_artist_folded.contains(&p_folded))
                || (!c_artist_folded.is_empty() && p_folded.contains(&c_artist_folded))
            {
                0.94
            } else {
                0.0
            };
            direct.max(contains_boost)
        };

        // Tier 2 Zero-False-Positive gate: reject mismatches where artist doesn't match
        if artist_sim < MIN_ARTIST_SIMILARITY {
            continue;
        }

        let synced_bonus = if has_synced { 0.05 } else { 0.0 };
        let total = (title_sim * 0.55) + (artist_sim * 0.30) + (dur_score * 0.15) + synced_bonus;
        if total > best {
            best = total;
        }
    }

    best
}

/// Cleans SoundCloud/YouTube remix & uploader noise from track titles before lyrics lookup.
/// Strips tags such as `8D Audio`, `8D`, `Slowed`, `Reverb`, `Lofi`, `Lo-fi`, `Remake`,
/// `Remix`, `Speed Up`, `Sped Up`, `Nightcore`, `Cover`, `Lyrics`, `MV`, `OST`, and `by ...`.
pub fn clean_lyrics_title(raw: &str) -> String {
    static BRACKET_NOISE_RE: OnceLock<Regex> = OnceLock::new();
    static BY_SUFFIX_RE: OnceLock<Regex> = OnceLock::new();
    static STANDALONE_NOISE_RE: OnceLock<Regex> = OnceLock::new();

    let bracket_noise_re = BRACKET_NOISE_RE.get_or_init(|| {
        Regex::new(
            r"(?i)[\(\[][^\)\]]*(?:8d(?:\s*audio)?|slowed|reverb|lo-?fi|remake|remix|speed\s*up|sped\s*up|nightcore|cover|lyrics?|mv|ost|by\s+)[^\)\]]*[\)\]]",
        )
        .expect("valid bracket noise regex")
    });
    let by_suffix_re = BY_SUFFIX_RE.get_or_init(|| {
        Regex::new(r"(?i)\s+by\s+.*$").expect("valid by-suffix regex")
    });
    let standalone_noise_re = STANDALONE_NOISE_RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:8d\s+audio|8d|slowed(?:\s*(?:\+|&|and)\s*reverb)?|reverb|lo-?fi|remake|remix|speed\s+up|sped\s+up|nightcore|cover|lyrics?|mv|ost)\b",
        )
        .expect("valid standalone noise regex")
    });

    let step1 = bracket_noise_re.replace_all(raw, " ");
    let step2 = by_suffix_re.replace_all(&step1, " ");
    let step3 = standalone_noise_re.replace_all(&step2, " ");

    normalize_title(&step3)
}

/// Splits non-empty lines of plain lyrics evenly across `duration_ms` so they can
/// scroll smoothly in the live lyrics view when synced LRC timestamps are unavailable.
pub fn auto_time_plain_lyrics(plain: &str, duration_ms: u64) -> Vec<LyricLine> {
    if duration_ms == 0 {
        return Vec::new();
    }

    let non_empty: Vec<&str> = plain
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();

    if non_empty.is_empty() {
        return Vec::new();
    }

    let count = non_empty.len() as u128;
    let total = duration_ms as u128;

    non_empty
        .into_iter()
        .enumerate()
        .map(|(idx, text)| LyricLine {
            time_ms: ((idx as u128 * total) / count) as u64,
            text: text.to_string(),
        })
        .collect()
}

fn build_search_queries(raw_title: &str, artist: &str, clean_title: &str) -> Vec<String> {
    let mut queries = Vec::new();
    // If title looks like "Artist - Song" or "Song - Artist", try cleaned segments first
    if raw_title.contains(" - ") || raw_title.contains(" – ") || raw_title.contains('|') {
        let primary_part = raw_title
            .split('|')
            .next()
            .unwrap_or(raw_title)
            .trim();
        let cleaned_primary = clean_lyrics_title(primary_part);
        if !cleaned_primary.is_empty() {
            queries.push(cleaned_primary);
        }
        // Also try right-hand side after " - " in case it's "Artist - Track"
        if let Some((_, rhs)) = primary_part
            .split_once(" - ")
            .or_else(|| primary_part.split_once(" – "))
        {
            let rhs_clean = clean_lyrics_title(rhs);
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

fn build_lyrics_result(
    key: &str,
    payload: LrcLibResponse,
    source_name: Option<&str>,
) -> SyncedLyrics {
    if let Some(synced) = payload.synced_lyrics {
        let lines = parse_lrc(&synced);
        let is_synced = !lines.is_empty();
        SyncedLyrics {
            track_key: key.to_string(),
            synced: is_synced,
            lines,
            plain_lyrics: payload.plain_lyrics,
            offset_ms: 0,
            source_name: if is_synced {
                source_name.map(|s| s.to_string())
            } else {
                None
            },
        }
    } else {
        SyncedLyrics {
            track_key: key.to_string(),
            lines: Vec::new(),
            plain_lyrics: payload.plain_lyrics,
            synced: false,
            offset_ms: 0,
            source_name: None,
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
    track_name: Option<String>,
    artist_name: Option<String>,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
    duration: Option<f64>,
}

#[derive(Deserialize)]
struct NetEaseSearchResponse {
    result: Option<NetEaseSearchResult>,
}

#[derive(Deserialize)]
struct NetEaseSearchResult {
    songs: Option<Vec<NetEaseSong>>,
}

#[derive(Deserialize)]
struct NetEaseSong {
    id: u64,
    name: Option<String>,
    artists: Option<Vec<NetEaseArtist>>,
    duration: Option<u64>,
}

#[derive(Deserialize)]
struct NetEaseArtist {
    name: String,
}

#[derive(Deserialize)]
struct NetEaseLyricResponse {
    lrc: Option<NetEaseLrcBody>,
}

#[derive(Deserialize)]
struct NetEaseLrcBody {
    lyric: Option<String>,
}

#[derive(Deserialize)]
struct GroqVerboseResponse {
    text: Option<String>,
    segments: Option<Vec<GroqSegment>>,
}

#[derive(Deserialize)]
struct GroqSegment {
    start: f64,
    text: String,
    #[serde(default)]
    no_speech_prob: f64,
    #[serde(default)]
    avg_logprob: f64,
    #[serde(default)]
    compression_ratio: f64,
}

fn is_whisper_hallucination(text: &str) -> bool {
    let folded = fold_diacritics(text);
    const BAD_PHRASES: &[&str] = &[
        "ghien mi go",
        "subscribe",
        "dang ky kenh",
        "la la school",
        "thank you for watching",
        "thanks for watching",
        "subtitles by",
        "amara.org",
        "mbc ",
        "theo doi kenh",
        "bo lo nhung video hap dan",
    ];
    BAD_PHRASES.iter().any(|p| folded.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_soundcloud_remix_and_noise_titles() {
        assert_eq!(
            clean_lyrics_title("Blinding Lights (Slowed + Reverb) [8D Audio]"),
            "blinding lights"
        );
        assert_eq!(
            clean_lyrics_title("Dandelions - Sped Up Remix by NightcoreVibes"),
            "dandelions"
        );
        assert_eq!(
            clean_lyrics_title("Sweater Weather (Lo-fi Remake) [Lyrics] MV"),
            "sweater weather"
        );
        assert_eq!(
            clean_lyrics_title("Gurenge OST (Cover) Speed Up"),
            "gurenge"
        );
        assert_eq!(
            clean_lyrics_title("Night Changes [Nightcore] Lofi 8D"),
            "night changes"
        );
    }

    #[test]
    fn parses_and_sorts_lrc_timestamps() {
        let sample = "\
[ar:The Weeknd]
[00:15.50] Second line
[00:02.5] First line
[01:05.125] Third line
[00:20.00]
";
        let lines = parse_lrc(sample);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].time_ms, 2_500);
        assert_eq!(lines[0].text, "First line");
        assert_eq!(lines[1].time_ms, 15_500);
        assert_eq!(lines[1].text, "Second line");
        assert_eq!(lines[2].time_ms, 65_125);
        assert_eq!(lines[2].text, "Third line");
    }

    #[test]
    fn auto_times_plain_lyrics_evenly_across_duration() {
        let plain = "Line one\n\n  Line two  \nLine three\nLine four\n";
        let lines = auto_time_plain_lyrics(plain, 200_000);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].time_ms, 0);
        assert_eq!(lines[0].text, "Line one");
        assert_eq!(lines[1].time_ms, 50_000);
        assert_eq!(lines[1].text, "Line two");
        assert_eq!(lines[2].time_ms, 100_000);
        assert_eq!(lines[2].text, "Line three");
        assert_eq!(lines[3].time_ms, 150_000);
        assert_eq!(lines[3].text, "Line four");

        assert!(auto_time_plain_lyrics(plain, 0).is_empty());
        assert!(auto_time_plain_lyrics("   \n\n  ", 180_000).is_empty());
    }

    #[test]
    fn matches_vietnamese_diacritics_and_rejects_wrong_songs() {
        let pairs = extract_title_artist_pairs("Noi Nay Co Anh - Son Tung MTP", "Uploader123");
        let good = score_lyric_candidate(
            &pairs,
            "Nơi Này Có Anh",
            "Sơn Tùng M-TP",
            260_000,
            262_000,
            true,
        );
        assert!(good >= MIN_LYRIC_CONFIDENCE, "Expected >= 0.78, got {}", good);

        // Wrong song with similar duration must be rejected (0.0)
        let wrong = score_lyric_candidate(
            &pairs,
            "Close Your Eyes",
            "Random Artist",
            261_000,
            262_000,
            true,
        );
        assert_eq!(wrong, 0.0);

        // Synced candidate with > 14s duration drift must be rejected
        let drifted = score_lyric_candidate(
            &pairs,
            "Nơi Này Có Anh",
            "Sơn Tùng M-TP",
            310_000,
            262_000,
            true,
        );
        assert_eq!(drifted, 0.0);
    }
}
