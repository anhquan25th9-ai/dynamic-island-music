use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../src/types/generated/")]
pub enum MusicSource {
    Spotify,
    Soundcloud,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct Track {
    pub id: String,
    pub source: MusicSource,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: u64,
    pub cover_url: Option<String>,
    pub isrc: Option<String>,
    pub stream_url: Option<String>,
    pub external_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct PlayerState {
    pub active_source: MusicSource,
    pub is_playing: bool,
    pub is_liked: bool,
    pub track: Option<Track>,
    pub progress_ms: u64,
    pub volume_percent: u8,
    pub spotify_connected: bool,
    pub soundcloud_connected: bool,
    pub error: Option<String>,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            active_source: MusicSource::Soundcloud,
            is_playing: false,
            is_liked: false,
            track: None,
            progress_ms: 0,
            volume_percent: 80,
            spotify_connected: false,
            soundcloud_connected: false,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct IslandBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for IslandBounds {
    fn default() -> Self {
        // Default compact pill centered inside the 480px wide window
        Self {
            x: 130.0,
            y: 12.0,
            width: 220.0,
            height: 36.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct PlaylistSummary {
    pub id: String,
    pub source: MusicSource,
    pub name: String,
    pub track_count: usize,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../src/types/generated/")]
pub enum SyncDirection {
    SpotifyToSoundcloud,
    SoundcloudToSpotify,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct SyncRequest {
    pub direction: SyncDirection,
    pub source_playlist_id: String,
    pub target_playlist_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../src/types/generated/")]
pub enum SyncStatus {
    Queued,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct SyncProgressEvent {
    pub job_id: String,
    pub status: SyncStatus,
    pub total: usize,
    pub processed: usize,
    pub matched: usize,
    pub skipped: usize,
    pub failed: usize,
    pub current_track: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct TrackMapping {
    pub spotify_id: String,
    pub soundcloud_id: String,
    pub isrc: Option<String>,
    pub title: String,
    pub artist: String,
    pub confidence: f64,
    pub synced_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct AuthStatus {
    pub spotify_connected: bool,
    pub soundcloud_connected: bool,
    pub spotify_client_id_configured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct SyncedLyrics {
    pub track_key: String,
    pub lines: Vec<LyricLine>,
    pub plain_lyrics: Option<String>,
    pub synced: bool,
    #[serde(default)]
    pub offset_ms: i64,
    #[serde(default)]
    pub source_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct LyricSearchCandidate {
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub source_name: String,
    #[serde(default)]
    pub preview_lines: Vec<String>,
    pub lyrics: SyncedLyrics,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct SearchResults {
    pub spotify: Vec<Track>,
    pub soundcloud: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct QueueState {
    pub current: Option<Track>,
    pub up_next: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct UnmatchedTrackItem {
    pub id: String,
    pub source_track: Track,
    pub target_source: MusicSource,
    pub target_playlist_id: String,
    pub candidates: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct AutoSyncRule {
    pub id: String,
    pub direction: SyncDirection,
    pub source_playlist_id: String,
    pub target_playlist_id: String,
    pub interval_minutes: u64,
    pub enabled: bool,
    pub last_run_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct SoundCloudAudioStream {
    pub track_id: String,
    pub stream_url: String,
    pub is_hls: bool,
    pub mime_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct LocalPlaylist {
    pub id: String,
    pub name: String,
    pub source_url: Option<String>,
    pub track_count: usize,
    pub cover_url: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/types/generated/")]
pub struct ImportedPlaylistResult {
    pub playlist: LocalPlaylist,
    pub tracks: Vec<Track>,
}
