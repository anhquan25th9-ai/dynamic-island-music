use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, Mutex};
use tracing::{error, info};

use crate::ipc::{
    AutoSyncRule, MusicSource, SyncDirection, SyncProgressEvent, SyncRequest, SyncStatus, Track,
    TrackMapping, UnmatchedTrackItem,
};
use crate::providers::soundcloud::SoundCloudProvider;
use crate::providers::spotify::SpotifyProvider;
use crate::providers::MusicProvider;
use crate::sync::db::SyncDatabase;
use crate::sync::matcher::{find_best_match, normalize_title};

struct SyncJob {
    job_id: String,
    request: SyncRequest,
}

/// Asynchronous bidirectional sync engine backed by a `tokio::sync::mpsc` worker queue,
/// persistent SQLite mapping cache, manual-match review queue, and background auto-sync scheduler.
pub struct SyncEngine {
    tx: mpsc::Sender<SyncJob>,
    pub db: SyncDatabase,
    pub unmatched: Arc<Mutex<Vec<UnmatchedTrackItem>>>,
    spotify: Arc<SpotifyProvider>,
    soundcloud: Arc<SoundCloudProvider>,
}

impl SyncEngine {
    pub fn start(
        app: AppHandle,
        spotify: Arc<SpotifyProvider>,
        soundcloud: Arc<SoundCloudProvider>,
        db: SyncDatabase,
    ) -> Self {
        let (tx, mut rx) = mpsc::channel::<SyncJob>(16);
        let worker_db = db.clone();
        let unmatched = Arc::new(Mutex::new(Vec::<UnmatchedTrackItem>::new()));
        let worker_unmatched = Arc::clone(&unmatched);
        let worker_sp = Arc::clone(&spotify);
        let worker_sc = Arc::clone(&soundcloud);

        tauri::async_runtime::spawn(async move {
            while let Some(job) = rx.recv().await {
                if let Err(err) = process_sync_job(
                    &app,
                    &worker_sp,
                    &worker_sc,
                    &worker_db,
                    &worker_unmatched,
                    &job,
                )
                .await
                {
                    error!("Sync job {} failed: {}", job.job_id, err);
                    let _ = app.emit(
                        "sync_progress",
                        SyncProgressEvent {
                            job_id: job.job_id.clone(),
                            status: SyncStatus::Failed,
                            total: 0,
                            processed: 0,
                            matched: 0,
                            skipped: 0,
                            failed: 0,
                            current_track: None,
                            message: err,
                        },
                    );
                }
            }
        });

        // Background Auto-Sync Scheduler (checks enabled rules every 60s)
        let sched_tx = tx.clone();
        let sched_db = db.clone();
        tauri::async_runtime::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(60));
            loop {
                ticker.tick().await;
                let Ok(rules) = sched_db.list_auto_sync_rules() else {
                    continue;
                };
                let now = chrono::Utc::now();
                for rule in rules.into_iter().filter(|r| r.enabled) {
                    let is_due = match &rule.last_run_at {
                        None => true,
                        Some(ts) => chrono::DateTime::parse_from_rfc3339(ts)
                            .map(|dt| {
                                let elapsed = now.signed_duration_since(dt.with_timezone(&chrono::Utc));
                                elapsed.num_minutes() >= rule.interval_minutes as i64
                            })
                            .unwrap_or(true),
                    };
                    if is_due {
                        let _ = sched_db.mark_auto_sync_ran(&rule.id);
                        let _ = sched_tx
                            .send(SyncJob {
                                job_id: format!("auto-{}", now.timestamp_millis()),
                                request: SyncRequest {
                                    direction: rule.direction,
                                    source_playlist_id: rule.source_playlist_id,
                                    target_playlist_id: rule.target_playlist_id,
                                },
                            })
                            .await;
                    }
                }
            }
        });

        Self {
            tx,
            db,
            unmatched,
            spotify,
            soundcloud,
        }
    }

    pub async fn enqueue(&self, request: SyncRequest) -> Result<String, String> {
        let job_id = format!("sync-{}", chrono::Utc::now().timestamp_millis());
        self.tx
            .send(SyncJob {
                job_id: job_id.clone(),
                request,
            })
            .await
            .map_err(|e| format!("Failed to enqueue sync job: {}", e))?;
        Ok(job_id)
    }

    pub async fn get_unmatched(&self) -> Vec<UnmatchedTrackItem> {
        self.unmatched.lock().await.clone()
    }

    /// Resolves a previously unmatched track manually: saves the chosen mapping to SQLite
    /// and adds the chosen track to the target playlist.
    pub async fn resolve_manual_match(
        &self,
        item_id: &str,
        chosen_track: Track,
    ) -> Result<Vec<UnmatchedTrackItem>, String> {
        let removed = {
            let mut guard = self.unmatched.lock().await;
            let pos = guard
                .iter()
                .position(|i| i.id == item_id)
                .ok_or_else(|| "Unmatched item not found".to_string())?;
            guard.remove(pos)
        };

        let (sp_id, sc_id, target_provider): (String, String, Arc<dyn MusicProvider>) =
            match removed.target_source {
                MusicSource::Soundcloud => (
                    removed.source_track.id.clone(),
                    chosen_track.id.clone(),
                    self.soundcloud.clone(),
                ),
                MusicSource::Spotify => (
                    chosen_track.id.clone(),
                    removed.source_track.id.clone(),
                    self.spotify.clone(),
                ),
            };

        let mapping = TrackMapping {
            spotify_id: sp_id,
            soundcloud_id: sc_id,
            isrc: removed
                .source_track
                .isrc
                .clone()
                .or_else(|| chosen_track.isrc.clone()),
            title: removed.source_track.title.clone(),
            artist: removed.source_track.artist.clone(),
            confidence: 1.0,
            synced_at: chrono::Utc::now().to_rfc3339(),
        };
        self.db.upsert_mapping(&mapping)?;

        target_provider
            .add_tracks_to_playlist(&removed.target_playlist_id, &[chosen_track.id])
            .await
            .map_err(|e| format!("Failed to add manually matched track: {}", e))?;

        Ok(self.unmatched.lock().await.clone())
    }

    pub fn save_auto_sync_rule(&self, rule: AutoSyncRule) -> Result<Vec<AutoSyncRule>, String> {
        self.db.upsert_auto_sync_rule(&rule)?;
        self.db.list_auto_sync_rules()
    }

    pub fn list_auto_sync_rules(&self) -> Result<Vec<AutoSyncRule>, String> {
        self.db.list_auto_sync_rules()
    }

    pub fn delete_auto_sync_rule(&self, id: &str) -> Result<Vec<AutoSyncRule>, String> {
        self.db.delete_auto_sync_rule(id)?;
        self.db.list_auto_sync_rules()
    }
}

async fn process_sync_job(
    app: &AppHandle,
    spotify: &Arc<SpotifyProvider>,
    soundcloud: &Arc<SoundCloudProvider>,
    db: &SyncDatabase,
    unmatched_store: &Arc<Mutex<Vec<UnmatchedTrackItem>>>,
    job: &SyncJob,
) -> Result<(), String> {
    let (source_provider, target_provider, target_source): (
        Arc<dyn MusicProvider>,
        Arc<dyn MusicProvider>,
        MusicSource,
    ) = match job.request.direction {
        SyncDirection::SpotifyToSoundcloud => {
            (spotify.clone(), soundcloud.clone(), MusicSource::Soundcloud)
        }
        SyncDirection::SoundcloudToSpotify => {
            (soundcloud.clone(), spotify.clone(), MusicSource::Spotify)
        }
    };

    let _ = app.emit(
        "sync_progress",
        SyncProgressEvent {
            job_id: job.job_id.clone(),
            status: SyncStatus::Running,
            total: 0,
            processed: 0,
            matched: 0,
            skipped: 0,
            failed: 0,
            current_track: None,
            message: "Fetching source playlist tracks...".to_string(),
        },
    );

    let source_tracks = source_provider
        .get_playlist_tracks(&job.request.source_playlist_id)
        .await
        .map_err(|e| format!("Failed to read source playlist: {}", e))?;

    let total = source_tracks.len();
    let mut processed = 0usize;
    let mut matched = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;
    let mut matched_target_ids: Vec<String> = Vec::new();
    let mut new_unmatched: Vec<UnmatchedTrackItem> = Vec::new();

    for track in &source_tracks {
        let cached_target_id = match job.request.direction {
            SyncDirection::SpotifyToSoundcloud => db.find_soundcloud_id(&track.id)?,
            SyncDirection::SoundcloudToSpotify => db.find_spotify_id(&track.id)?,
        };

        if let Some(existing_target_id) = cached_target_id {
            skipped += 1;
            processed += 1;
            matched_target_ids.push(existing_target_id);
            emit_progress(
                app,
                &job.job_id,
                SyncStatus::Running,
                total,
                processed,
                matched,
                skipped,
                failed,
                Some(format!("{} - {}", track.artist, track.title)),
                "Cached match found in SQLite".to_string(),
            );
            continue;
        }

        let query = format!("{} {}", normalize_title(&track.title), track.artist);
        match target_provider.search_tracks(&query, 8).await {
            Ok(candidates) => {
                if let Some(best) = find_best_match(track, &candidates) {
                    let (sp_id, sc_id) = match job.request.direction {
                        SyncDirection::SpotifyToSoundcloud => {
                            (track.id.clone(), best.track.id.clone())
                        }
                        SyncDirection::SoundcloudToSpotify => {
                            (best.track.id.clone(), track.id.clone())
                        }
                    };

                    let mapping = TrackMapping {
                        spotify_id: sp_id,
                        soundcloud_id: sc_id,
                        isrc: track.isrc.clone().or_else(|| best.track.isrc.clone()),
                        title: track.title.clone(),
                        artist: track.artist.clone(),
                        confidence: best.confidence,
                        synced_at: chrono::Utc::now().to_rfc3339(),
                    };
                    let _ = db.upsert_mapping(&mapping);
                    matched_target_ids.push(best.track.id.clone());
                    matched += 1;
                } else {
                    failed += 1;
                    new_unmatched.push(UnmatchedTrackItem {
                        id: format!("{}-{}", job.job_id, track.id),
                        source_track: track.clone(),
                        target_source,
                        target_playlist_id: job.request.target_playlist_id.clone(),
                        candidates: candidates.into_iter().take(3).collect(),
                    });
                }
            }
            Err(_) => {
                failed += 1;
            }
        }

        processed += 1;
        emit_progress(
            app,
            &job.job_id,
            SyncStatus::Running,
            total,
            processed,
            matched,
            skipped,
            failed,
            Some(format!("{} - {}", track.artist, track.title)),
            format!("Matching {}/{}", processed, total),
        );
    }

    if !new_unmatched.is_empty() {
        let mut guard = unmatched_store.lock().await;
        *guard = new_unmatched;
    }

    if !matched_target_ids.is_empty() {
        target_provider
            .add_tracks_to_playlist(&job.request.target_playlist_id, &matched_target_ids)
            .await
            .map_err(|e| format!("Failed to write to target playlist: {}", e))?;
    }

    info!(
        "Sync job {} completed: {} matched, {} cached, {} unmatched",
        job.job_id, matched, skipped, failed
    );

    emit_progress(
        app,
        &job.job_id,
        SyncStatus::Completed,
        total,
        processed,
        matched,
        skipped,
        failed,
        None,
        format!(
            "Sync complete: {} new matches, {} cached, {} unmatched",
            matched, skipped, failed
        ),
    );

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_progress(
    app: &AppHandle,
    job_id: &str,
    status: SyncStatus,
    total: usize,
    processed: usize,
    matched: usize,
    skipped: usize,
    failed: usize,
    current_track: Option<String>,
    message: String,
) {
    let _ = app.emit(
        "sync_progress",
        SyncProgressEvent {
            job_id: job_id.to_string(),
            status,
            total,
            processed,
            matched,
            skipped,
            failed,
            current_track,
            message,
        },
    );
}
