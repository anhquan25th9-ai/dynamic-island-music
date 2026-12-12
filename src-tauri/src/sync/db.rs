use rusqlite::{params, Connection, OptionalExtension};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tracing::info;

use crate::ipc::{AutoSyncRule, MusicSource, SyncDirection, SyncedLyrics, Track, TrackMapping};

/// Thread-safe SQLite store for cross-platform track ID mappings (`spotify_id <-> soundcloud_id`)
/// to prevent duplicate syncing and speed up repeated sync runs.
#[derive(Clone)]
pub struct SyncDatabase {
    conn: Arc<Mutex<Connection>>,
}

impl SyncDatabase {
    pub fn open_default() -> Result<Self, String> {
        let mut dir = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
        dir.push("DynamicIslandMusic");
        std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create data dir: {}", e))?;
        let db_path = dir.join("sync_cache.db");
        info!("Opening SQLite sync cache at {:?}", db_path);

        let conn = Connection::open(&db_path)
            .map_err(|e| format!("Failed to open SQLite database: {}", e))?;

        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS track_mappings (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                spotify_id TEXT NOT NULL UNIQUE,
                soundcloud_id TEXT NOT NULL UNIQUE,
                isrc TEXT,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                confidence REAL NOT NULL,
                synced_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_mappings_spotify ON track_mappings(spotify_id);
            CREATE INDEX IF NOT EXISTS idx_mappings_soundcloud ON track_mappings(soundcloud_id);
            CREATE TABLE IF NOT EXISTS auto_sync_rules (
                id TEXT PRIMARY KEY,
                direction TEXT NOT NULL,
                source_playlist_id TEXT NOT NULL,
                target_playlist_id TEXT NOT NULL,
                interval_minutes INTEGER NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                last_run_at TEXT
            );
            CREATE TABLE IF NOT EXISTS custom_lyrics (
                track_id TEXT PRIMARY KEY,
                lyrics_json TEXT NOT NULL,
                offset_ms INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS play_history (
                track_id TEXT PRIMARY KEY,
                source TEXT NOT NULL,
                track_json TEXT NOT NULL,
                played_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_play_history_played_at ON play_history(played_at DESC);
            ",
        )
        .map_err(|e| format!("Failed to initialize SQLite schema: {}", e))?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn find_soundcloud_id(&self, spotify_id: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.query_row(
            "SELECT soundcloud_id FROM track_mappings WHERE spotify_id = ?1",
            params![spotify_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn find_spotify_id(&self, soundcloud_id: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.query_row(
            "SELECT spotify_id FROM track_mappings WHERE soundcloud_id = ?1",
            params![soundcloud_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn upsert_mapping(&self, mapping: &TrackMapping) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "
            INSERT INTO track_mappings (spotify_id, soundcloud_id, isrc, title, artist, confidence, synced_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(spotify_id) DO UPDATE SET
                soundcloud_id = excluded.soundcloud_id,
                isrc = excluded.isrc,
                confidence = excluded.confidence,
                synced_at = excluded.synced_at
            ",
            params![
                mapping.spotify_id,
                mapping.soundcloud_id,
                mapping.isrc,
                mapping.title,
                mapping.artist,
                mapping.confidence,
                mapping.synced_at
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_mappings(&self, limit: usize) -> Result<Vec<TrackMapping>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT spotify_id, soundcloud_id, isrc, title, artist, confidence, synced_at
                 FROM track_mappings
                 ORDER BY synced_at DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map(params![limit as i64], |row| {
                Ok(TrackMapping {
                    spotify_id: row.get(0)?,
                    soundcloud_id: row.get(1)?,
                    isrc: row.get(2)?,
                    title: row.get(3)?,
                    artist: row.get(4)?,
                    confidence: row.get(5)?,
                    synced_at: row.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row.map_err(|e| e.to_string())?);
        }
        Ok(results)
    }

    pub fn upsert_auto_sync_rule(&self, rule: &AutoSyncRule) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let dir_str = match rule.direction {
            SyncDirection::SpotifyToSoundcloud => "spotify_to_soundcloud",
            SyncDirection::SoundcloudToSpotify => "soundcloud_to_spotify",
        };
        conn.execute(
            "
            INSERT INTO auto_sync_rules (id, direction, source_playlist_id, target_playlist_id, interval_minutes, enabled, last_run_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(id) DO UPDATE SET
                direction = excluded.direction,
                source_playlist_id = excluded.source_playlist_id,
                target_playlist_id = excluded.target_playlist_id,
                interval_minutes = excluded.interval_minutes,
                enabled = excluded.enabled,
                last_run_at = excluded.last_run_at
            ",
            params![
                rule.id,
                dir_str,
                rule.source_playlist_id,
                rule.target_playlist_id,
                rule.interval_minutes as i64,
                if rule.enabled { 1 } else { 0 },
                rule.last_run_at
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_auto_sync_rules(&self) -> Result<Vec<AutoSyncRule>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, direction, source_playlist_id, target_playlist_id, interval_minutes, enabled, last_run_at
                 FROM auto_sync_rules",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], |row| {
                let dir_str: String = row.get(1)?;
                let direction = if dir_str == "soundcloud_to_spotify" {
                    SyncDirection::SoundcloudToSpotify
                } else {
                    SyncDirection::SpotifyToSoundcloud
                };
                Ok(AutoSyncRule {
                    id: row.get(0)?,
                    direction,
                    source_playlist_id: row.get(2)?,
                    target_playlist_id: row.get(3)?,
                    interval_minutes: row.get::<_, i64>(4)?.max(5) as u64,
                    enabled: row.get::<_, i64>(5)? != 0,
                    last_run_at: row.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;

        let mut rules = Vec::new();
        for r in rows {
            rules.push(r.map_err(|e| e.to_string())?);
        }
        Ok(rules)
    }

    pub fn delete_auto_sync_rule(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM auto_sync_rules WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn mark_auto_sync_ran(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE auto_sync_rules SET last_run_at = ?1 WHERE id = ?2",
            params![now, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_custom_lyrics(&self, track_id: &str) -> Result<Option<(SyncedLyrics, i64)>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let row: Option<(String, i64)> = conn
            .query_row(
                "SELECT lyrics_json, offset_ms FROM custom_lyrics WHERE track_id = ?1",
                params![track_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        match row {
            Some((lyrics_json, offset_ms)) => {
                let mut lyrics: SyncedLyrics = serde_json::from_str(&lyrics_json)
                    .map_err(|e| format!("Failed to deserialize custom lyrics: {}", e))?;
                lyrics.offset_ms = offset_ms;
                Ok(Some((lyrics, offset_ms)))
            }
            None => Ok(None),
        }
    }

    pub fn save_custom_lyrics(
        &self,
        track_id: &str,
        lyrics: &SyncedLyrics,
        offset_ms: i64,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let mut to_store = lyrics.clone();
        to_store.offset_ms = offset_ms;
        let lyrics_json = serde_json::to_string(&to_store)
            .map_err(|e| format!("Failed to serialize custom lyrics: {}", e))?;
        let now = chrono::Utc::now().to_rfc3339();

        conn.execute(
            "
            INSERT INTO custom_lyrics (track_id, lyrics_json, offset_ms, updated_at)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(track_id) DO UPDATE SET
                lyrics_json = excluded.lyrics_json,
                offset_ms = excluded.offset_ms,
                updated_at = excluded.updated_at
            ",
            params![track_id, lyrics_json, offset_ms, now],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn save_lyric_offset(&self, track_id: &str, offset_ms: i64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let now = chrono::Utc::now().to_rfc3339();
        let updated = conn
            .execute(
                "UPDATE custom_lyrics SET offset_ms = ?1, updated_at = ?2 WHERE track_id = ?3",
                params![offset_ms, now, track_id],
            )
            .map_err(|e| e.to_string())?;

        if updated == 0 {
            let placeholder = SyncedLyrics {
                track_key: track_id.to_string(),
                lines: Vec::new(),
                plain_lyrics: None,
                synced: false,
                offset_ms,
                source_name: None,
            };
            let lyrics_json = serde_json::to_string(&placeholder)
                .map_err(|e| format!("Failed to serialize offset placeholder: {}", e))?;
            conn.execute(
                "
                INSERT INTO custom_lyrics (track_id, lyrics_json, offset_ms, updated_at)
                VALUES (?1, ?2, ?3, ?4)
                ",
                params![track_id, lyrics_json, offset_ms, now],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn record_play_history(&self, track: &Track) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let source_str = match track.source {
            MusicSource::Spotify => "spotify",
            MusicSource::Soundcloud => "soundcloud",
        };
        let track_json = serde_json::to_string(track)
            .map_err(|e| format!("Failed to serialize track for play history: {}", e))?;
        let now = chrono::Utc::now().to_rfc3339();

        conn.execute(
            "
            INSERT INTO play_history (track_id, source, track_json, played_at)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(track_id) DO UPDATE SET
                source = excluded.source,
                track_json = excluded.track_json,
                played_at = excluded.played_at
            ",
            params![track.id, source_str, track_json, now],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_play_history(&self, limit: usize) -> Result<Vec<Track>, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT track_json FROM play_history
                 ORDER BY played_at DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map(params![limit as i64], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;

        let mut tracks = Vec::new();
        for row in rows {
            let json_str = row.map_err(|e| e.to_string())?;
            if let Ok(track) = serde_json::from_str::<Track>(&json_str) {
                tracks.push(track);
            }
        }
        Ok(tracks)
    }
}
