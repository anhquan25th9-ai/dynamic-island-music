# IPC Contract — Dynamic Island Desktop Music Player

This document defines the strict communication boundary between the **Rust Core Backend** (`src-tauri`) and the **React/TypeScript Frontend** (`src`). All Rust IPC structs derive `ts_rs::TS` so TypeScript bindings can be regenerated via `cargo test export_bindings`.

## 1. Data Flow Architecture

```
[Global Media Keys] ──► [shortcuts.rs] ──► [UnifiedPlayer (Arc<Mutex<PlayerState>>)]
                                                    │
[Frontend React UI] ◄── Tauri Events ───────────────┤
   │  (player_state_changed, sync_progress)         │
   │                                                ▼
   ├── Tauri Commands (invoke) ───────────► [MusicProvider Trait]
   │     • Playback: toggle_play, next_track,       ├── SpotifyProvider (OAuth2 PKCE + Connect API)
   │       prev_track, seek, set_volume,            └── SoundCloudProvider (v2 API + Rodio Audio)
   │       switch_source, get_player_state
   │     • Window: set_ignore_cursor_events,
   │       update_island_bounds, recenter_island
   │     • Auth: start_spotify_auth,
   │       save_soundcloud_token, get_auth_status,
   │       logout_provider
   │     • Sync: get_playlists, start_sync,
   │       get_sync_mappings
   │                                                ▼
   └── Dynamic Hit-Testing ◄── [window.rs Cursor Watcher] ──► [SyncEngine (mpsc) + SQLite Cache]
```

## 2. Shared Types (`src-tauri/src/ipc.rs` ↔ `src/types/ipc.ts`)

| Type | Fields | Description |
|------|--------|-------------|
| `MusicSource` | `"spotify" \| "soundcloud"` | Active or target music platform |
| `Track` | `id`, `source`, `title`, `artist`, `album`, `duration_ms`, `cover_url`, `isrc`, `stream_url`, `external_url` | Unified track representation |
| `PlayerState` | `active_source`, `is_playing`, `track`, `progress_ms`, `volume_percent`, `spotify_connected`, `soundcloud_connected`, `error` | Full playback state emitted to UI |
| `IslandBounds` | `x`, `y`, `width`, `height` | Active pill rectangle (logical px inside window) for click-through hit testing |
| `PlaylistSummary` | `id`, `source`, `name`, `track_count`, `cover_url` | Playlist metadata for Sync Drawer |
| `SyncDirection` | `"spotify_to_soundcloud" \| "soundcloud_to_spotify"` | Direction of playlist sync |
| `SyncRequest` | `direction`, `source_playlist_id`, `target_playlist_id` | Payload to enqueue a sync job |
| `SyncProgressEvent` | `job_id`, `status`, `total`, `processed`, `matched`, `skipped`, `failed`, `current_track`, `message` | Real-time sync progress event |
| `TrackMapping` | `spotify_id`, `soundcloud_id`, `isrc`, `title`, `artist`, `confidence`, `synced_at` | SQLite cached cross-platform match |
| `AuthStatus` | `spotify_connected`, `soundcloud_connected`, `spotify_client_id_configured` | Connection status of providers |

## 3. Tauri Commands (`invoke`)

- **Window & Physics (Agent 1)**
  - `set_ignore_cursor_events(ignore: bool) -> Result<(), String>`
  - `update_island_bounds(bounds: IslandBounds) -> Result<(), String>`
  - `recenter_island() -> Result<(), String>`
- **Playback & Auth (Agent 2)**
  - `get_player_state() -> Result<PlayerState, String>`
  - `toggle_play() -> Result<PlayerState, String>`
  - `next_track() -> Result<PlayerState, String>`
  - `prev_track() -> Result<PlayerState, String>`
  - `seek(position_ms: u64) -> Result<PlayerState, String>`
  - `set_volume(volume_percent: u8) -> Result<PlayerState, String>`
  - `switch_source(source: MusicSource) -> Result<PlayerState, String>`
  - `play_soundcloud_track(track: Track) -> Result<PlayerState, String>`
  - `get_auth_status() -> Result<AuthStatus, String>`
  - `start_spotify_auth(client_id: String) -> Result<AuthStatus, String>`
  - `save_soundcloud_token(oauth_token: Option<String>) -> Result<AuthStatus, String>`
  - `logout_provider(source: MusicSource) -> Result<AuthStatus, String>`
- **Sync Engine (Agent 3)**
  - `get_playlists(source: MusicSource) -> Result<Vec<PlaylistSummary>, String>`
  - `start_sync(request: SyncRequest) -> Result<String, String>`
  - `get_sync_mappings() -> Result<Vec<TrackMapping>, String>`

## 4. Tauri Events (`listen`)

- `player_state_changed`: Payload `PlayerState` — emitted whenever playback state changes.
- `sync_progress`: Payload `SyncProgressEvent` — emitted per track during sync.
- `island_hover_changed`: Payload `bool` — emitted by Rust cursor hit-tester when pointer enters/exits the pill bounds.
