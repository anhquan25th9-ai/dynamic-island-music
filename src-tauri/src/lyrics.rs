use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;

use crate::ipc::{LyricLine, LyricSearchCandidate, SyncedLyrics};
use crate::sync::db::SyncDatabase;
use crate::sync::matcher::normalize_title;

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
                .build()
                .expect("Failed to build lyrics HTTP client"),
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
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
        let key = format!("{}::{}", artist.to_lowercase(), clean_title);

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

        let mut plain_fallback: Option<String> = None;

        // 2a. Exact lookup via LRCLIB /api/get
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
                    let mut parsed = build_lyrics_result(&key, payload, Some("LRCLIB"));
                    if parsed.synced {
                        parsed.offset_ms = persisted_offset_ms;
                        self.cache.lock().await.insert(key, parsed.clone());
                        return Ok(parsed);
                    }
                    if plain_fallback.is_none() {
                        plain_fallback = parsed.plain_lyrics;
                    }
                }
            }
        }

        // 2b. Smart fallback via LRCLIB /api/search
        let search_queries = build_search_queries(title, artist, &clean_title);
        for query in &search_queries {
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
                            let mut parsed = build_lyrics_result(&key, best, Some("LRCLIB"));
                            if parsed.synced {
                                parsed.offset_ms = persisted_offset_ms;
                                self.cache.lock().await.insert(key, parsed.clone());
                                return Ok(parsed);
                            }
                            if plain_fallback.is_none() {
                                plain_fallback = parsed.plain_lyrics;
                            }
                        }
                    }
                }
            }
        }

        // 3. NetEase Cloud Music API fallback for synced lyrics
        for query in search_queries.iter().take(2) {
            if let Some((lines, raw_plain)) = self.fetch_netease_lyrics(query, duration_ms).await {
                if !lines.is_empty() {
                    let result = SyncedLyrics {
                        track_key: key.clone(),
                        lines,
                        plain_lyrics: raw_plain,
                        synced: true,
                        offset_ms: persisted_offset_ms,
                        source_name: Some("NetEase".to_string()),
                    };
                    self.cache.lock().await.insert(key, result.clone());
                    return Ok(result);
                }
                if plain_fallback.is_none() {
                    plain_fallback = raw_plain;
                }
            }
        }

        // 4. Plain-lyrics auto-timing fallback
        if let Some(plain) = plain_fallback {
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
                source_name: Some("LRCLIB".to_string()),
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

            results.push(LyricSearchCandidate {
                title,
                artist,
                duration_ms,
                source_name,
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
        target_duration_ms: u64,
    ) -> Option<(Vec<LyricLine>, Option<String>)> {
        let search_resp = self
            .http
            .get("https://music.163.com/api/search/get/web")
            .header("Referer", "https://music.163.com/")
            .query(&[("s", query), ("type", "1"), ("limit", "5")])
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

        let best_song = if target_duration_ms > 0 {
            songs
                .into_iter()
                .min_by_key(|s| s.duration.unwrap_or(0).abs_diff(target_duration_ms))?
        } else {
            songs.into_iter().next()?
        };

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
            Some((lines, Some(plain)))
        } else {
            Some((Vec::new(), Some(trimmed.to_string())))
        }
    }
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
    duration: Option<u64>,
}

#[derive(Deserialize)]
struct NetEaseLyricResponse {
    lrc: Option<NetEaseLrcBody>,
}

#[derive(Deserialize)]
struct NetEaseLrcBody {
    lyric: Option<String>,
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
}
