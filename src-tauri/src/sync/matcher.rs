use regex::Regex;
use std::sync::OnceLock;
use strsim::jaro_winkler;

use crate::ipc::Track;

const MAX_DURATION_DIFF_MS: u64 = 3_000;
const AUTO_MATCH_THRESHOLD: f64 = 0.84;

#[derive(Debug, Clone)]
pub struct MatchCandidate<'a> {
    pub track: &'a Track,
    pub confidence: f64,
    pub matched_by_isrc: bool,
}

/// Strips noisy suffixes such as `(Official Video)`, `[Lyrics]`, `(Official Audio)`,
/// `feat. ...`, and normalizes punctuation & whitespace for reliable fuzzy matching.
pub fn normalize_title(raw: &str) -> String {
    static NOISE_RE: OnceLock<Regex> = OnceLock::new();
    static FEAT_RE: OnceLock<Regex> = OnceLock::new();
    static NON_ALNUM_RE: OnceLock<Regex> = OnceLock::new();

    let noise_re = NOISE_RE.get_or_init(|| {
        Regex::new(r"(?i)[\(\[](official\s*(music\s*)?(video|audio|visualizer|mv)|lyrics?|lyric\s*video|hd|4k|hq|audio\s*only|remastered(\s*\d{4})?)[\)\]]")
            .expect("valid noise regex")
    });
    let feat_re = FEAT_RE.get_or_init(|| {
        Regex::new(r"(?i)(\s*[\(\[]?\s*(feat\.?|ft\.?|featuring)\s+[^\)\]]+[\)\]]?)")
            .expect("valid feat regex")
    });
    let non_alnum_re =
        NON_ALNUM_RE.get_or_init(|| Regex::new(r"[^\p{L}\p{N}\s]+").expect("valid alnum regex"));

    let step1 = noise_re.replace_all(raw, " ");
    let step2 = feat_re.replace_all(&step1, " ");
    let step3 = non_alnum_re.replace_all(&step2, " ");

    step3
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub fn normalize_artist(raw: &str) -> String {
    static SEP_RE: OnceLock<Regex> = OnceLock::new();
    let sep_re = SEP_RE
        .get_or_init(|| Regex::new(r"(?i)(\bfeat\.?\b|\bft\.?\b|[,&/])").expect("valid sep regex"));

    let cleaned = sep_re.replace_all(raw, " ");
    cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Computes match confidence between a source track and a candidate track on the target platform.
/// 1. Exact ISRC match yields 1.0 immediately.
/// 2. Otherwise requires duration difference <= 3 seconds (when both durations are known)
///    and combines Jaro-Winkler similarity on normalized title (55%) + artist (35%) + duration score (10%).
pub fn score_track_match(source: &Track, candidate: &Track) -> (f64, bool) {
    if let (Some(src_isrc), Some(cand_isrc)) = (&source.isrc, &candidate.isrc) {
        if !src_isrc.is_empty() && src_isrc.eq_ignore_ascii_case(cand_isrc) {
            return (1.0, true);
        }
    }

    if source.duration_ms > 0 && candidate.duration_ms > 0 {
        let diff = source.duration_ms.abs_diff(candidate.duration_ms);
        if diff > MAX_DURATION_DIFF_MS {
            return (0.0, false);
        }
    }

    let src_title = normalize_title(&source.title);
    let cand_title = normalize_title(&candidate.title);
    let title_sim = jaro_winkler(&src_title, &cand_title);

    let src_artist = normalize_artist(&source.artist);
    let cand_artist = normalize_artist(&candidate.artist);

    // SoundCloud titles frequently include "Artist - Title"; handle that gracefully
    let artist_sim = if cand_artist.is_empty() {
        0.5
    } else {
        let direct = jaro_winkler(&src_artist, &cand_artist);
        let in_title = if cand_title.contains(&src_artist) && !src_artist.is_empty() {
            0.92
        } else {
            0.0
        };
        direct.max(in_title)
    };

    let duration_score = if source.duration_ms > 0 && candidate.duration_ms > 0 {
        let diff = source.duration_ms.abs_diff(candidate.duration_ms) as f64;
        (1.0 - (diff / MAX_DURATION_DIFF_MS as f64)).clamp(0.0, 1.0)
    } else {
        0.5
    };

    let combined = (title_sim * 0.55) + (artist_sim * 0.35) + (duration_score * 0.10);
    (combined, false)
}

pub fn find_best_match<'a>(
    source: &Track,
    candidates: &'a [Track],
) -> Option<MatchCandidate<'a>> {
    let mut best: Option<MatchCandidate<'a>> = None;

    for cand in candidates {
        let (confidence, matched_by_isrc) = score_track_match(source, cand);
        if confidence >= AUTO_MATCH_THRESHOLD {
            let is_better = best
                .as_ref()
                .map(|b| confidence > b.confidence)
                .unwrap_or(true);
            if is_better {
                best = Some(MatchCandidate {
                    track: cand,
                    confidence,
                    matched_by_isrc,
                });
            }
        }
    }

    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::MusicSource;

    fn make_track(
        source: MusicSource,
        title: &str,
        artist: &str,
        duration_ms: u64,
        isrc: Option<&str>,
    ) -> Track {
        Track {
            id: "test-id".to_string(),
            source,
            title: title.to_string(),
            artist: artist.to_string(),
            album: None,
            duration_ms,
            cover_url: None,
            isrc: isrc.map(|s| s.to_string()),
            stream_url: None,
            external_url: None,
        }
    }

    #[test]
    fn strips_video_and_lyrics_noise() {
        assert_eq!(
            normalize_title("Blinding Lights (Official Video) [Lyrics]"),
            "blinding lights"
        );
        assert_eq!(
            normalize_title("Starboy (feat. Daft Punk) (Official Audio)"),
            "starboy"
        );
    }

    #[test]
    fn exact_isrc_matches_with_full_confidence() {
        let a = make_track(
            MusicSource::Spotify,
            "Blinding Lights",
            "The Weeknd",
            200_000,
            Some("USUG11904206"),
        );
        let b = make_track(
            MusicSource::Soundcloud,
            "Different Title",
            "Uploader",
            205_000,
            Some("USUG11904206"),
        );
        let (score, by_isrc) = score_track_match(&a, &b);
        assert!(by_isrc);
        assert_eq!(score, 1.0);
    }

    #[test]
    fn rejects_tracks_with_duration_mismatch_over_3_seconds() {
        let a = make_track(
            MusicSource::Spotify,
            "Midnight City",
            "M83",
            243_000,
            None,
        );
        let b = make_track(
            MusicSource::Soundcloud,
            "Midnight City (Official Audio)",
            "M83",
            250_000,
            None,
        );
        let (score, _) = score_track_match(&a, &b);
        assert_eq!(score, 0.0);
    }

    #[test]
    fn matches_fuzzy_title_and_duration_within_tolerance() {
        let a = make_track(
            MusicSource::Spotify,
            "Midnight City",
            "M83",
            243_000,
            None,
        );
        let b = make_track(
            MusicSource::Soundcloud,
            "Midnight City (Official Audio)",
            "M83",
            244_500,
            None,
        );
        let candidates = [b];
        let best = find_best_match(&a, &candidates);
        assert!(best.is_some());
        assert!(best.unwrap().confidence >= AUTO_MATCH_THRESHOLD);
    }
}
