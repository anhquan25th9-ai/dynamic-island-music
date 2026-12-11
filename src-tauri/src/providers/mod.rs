pub mod audio;
pub mod auth;
pub mod soundcloud;
pub mod spotify;

use async_trait::async_trait;
use thiserror::Error;

use crate::ipc::{MusicSource, PlaylistSummary, Track};

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("Not authenticated with {0}")]
    NotAuthenticated(String),
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("API error ({status}): {message}")]
    Api { status: u16, message: String },
    #[error("Auth error: {0}")]
    Auth(String),
    #[error("Audio playback error: {0}")]
    Audio(String),
    #[error("No active playback device found")]
    NoActiveDevice,
    #[error("Operation unsupported: {0}")]
    Unsupported(String),
}

#[derive(Debug, Clone)]
pub struct PlaybackSnapshot {
    pub is_playing: bool,
    pub track: Option<Track>,
    pub progress_ms: u64,
    pub volume_percent: u8,
}

#[async_trait]
pub trait MusicProvider: Send + Sync {
    fn source(&self) -> MusicSource;
    async fn is_authenticated(&self) -> bool;
    async fn get_playback_state(&self) -> Result<Option<PlaybackSnapshot>, ProviderError>;
    async fn toggle_play(&self) -> Result<bool, ProviderError>;
    async fn next_track(&self) -> Result<(), ProviderError>;
    async fn prev_track(&self) -> Result<(), ProviderError>;
    async fn seek(&self, position_ms: u64) -> Result<(), ProviderError>;
    async fn set_volume(&self, volume_percent: u8) -> Result<(), ProviderError>;
    async fn get_playlists(&self) -> Result<Vec<PlaylistSummary>, ProviderError>;
    async fn get_playlist_tracks(&self, playlist_id: &str) -> Result<Vec<Track>, ProviderError>;
    async fn search_tracks(&self, query: &str, limit: usize) -> Result<Vec<Track>, ProviderError>;
    async fn add_tracks_to_playlist(
        &self,
        playlist_id: &str,
        track_ids: &[String],
    ) -> Result<usize, ProviderError>;
    async fn toggle_like(
        &self,
        _track_id: &str,
        currently_liked: bool,
    ) -> Result<bool, ProviderError> {
        Ok(!currently_liked)
    }
    async fn get_queue(&self) -> Result<Vec<Track>, ProviderError> {
        Ok(Vec::new())
    }
}
