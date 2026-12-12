import { invoke } from "@tauri-apps/api/core";

export type MusicSource = "spotify" | "soundcloud";

export interface Track {
  id: string;
  source: MusicSource;
  title: string;
  artist: string;
  album: string | null;
  duration_ms: number;
  cover_url: string | null;
  isrc: string | null;
  stream_url: string | null;
  external_url: string | null;
}

export interface PlayerState {
  active_source: MusicSource;
  is_playing: boolean;
  is_liked: boolean;
  track: Track | null;
  progress_ms: number;
  volume_percent: number;
  spotify_connected: boolean;
  soundcloud_connected: boolean;
  error: string | null;
}

export interface IslandBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export type IslandAlignment = "left" | "center" | "right";

export interface LocalPlaylist {
  id: string;
  name: string;
  source_url: string | null;
  track_count: number;
  cover_url: string | null;
  created_at: string;
}

export interface ImportedPlaylistResult {
  playlist: LocalPlaylist;
  tracks: Track[];
}

export interface PlaylistSummary {
  id: string;
  source: MusicSource;
  name: string;
  track_count: number;
  cover_url: string | null;
}

export type SyncDirection = "spotify_to_soundcloud" | "soundcloud_to_spotify";
export type SyncStatus = "queued" | "running" | "completed" | "failed";

export interface SyncRequest {
  direction: SyncDirection;
  source_playlist_id: string;
  target_playlist_id: string;
}

export interface SyncProgressEvent {
  job_id: string;
  status: SyncStatus;
  total: number;
  processed: number;
  matched: number;
  skipped: number;
  failed: number;
  current_track: string | null;
  message: string;
}

export interface TrackMapping {
  spotify_id: string;
  soundcloud_id: string;
  isrc: string | null;
  title: string;
  artist: string;
  confidence: number;
  synced_at: string;
}

export interface AuthStatus {
  spotify_connected: boolean;
  soundcloud_connected: boolean;
  spotify_client_id_configured: boolean;
}

export interface LyricLine {
  time_ms: number;
  text: string;
}

export interface SyncedLyrics {
  track_key: string;
  lines: LyricLine[];
  plain_lyrics: string | null;
  synced: boolean;
  offset_ms: number;
  source_name: string | null;
}

export interface LyricSearchCandidate {
  title: string;
  artist: string;
  duration_ms: number;
  source_name: string;
  preview_lines?: string[];
  lyrics: SyncedLyrics;
}

export interface SearchResults {
  spotify: Track[];
  soundcloud: Track[];
}

export interface QueueState {
  current: Track | null;
  up_next: Track[];
}

export interface UnmatchedTrackItem {
  id: string;
  source_track: Track;
  target_source: MusicSource;
  target_playlist_id: string;
  candidates: Track[];
}

export interface AutoSyncRule {
  id: string;
  direction: SyncDirection;
  source_playlist_id: string;
  target_playlist_id: string;
  interval_minutes: number;
  enabled: boolean;
  last_run_at: string | null;
}

export interface SoundCloudAudioStream {
  track_id: string;
  stream_url: string;
  is_hls: boolean;
  mime_type: string;
}

export const isTauriRuntime = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export const ipc = {
  setIgnoreCursorEvents: (ignore: boolean) =>
    invoke<void>("set_ignore_cursor_events", { ignore }),
  setClickThroughMode: (enabled: boolean) =>
    invoke<void>("set_click_through_mode", { enabled }),
  setDrawerLock: (locked: boolean) =>
    invoke<void>("set_drawer_lock", { locked }),
  updateIslandBounds: (bounds: IslandBounds) =>
    invoke<void>("update_island_bounds", { bounds }),
  recenterIsland: () => invoke<void>("recenter_island"),
  setIslandAlignment: (align: IslandAlignment, cycleMonitor: boolean) =>
    invoke<void>("set_island_alignment", { align, cycleMonitor }),

  getPlayerState: () => invoke<PlayerState>("get_player_state"),
  togglePlay: () => invoke<PlayerState>("toggle_play"),
  nextTrack: () => invoke<PlayerState>("next_track"),
  prevTrack: () => invoke<PlayerState>("prev_track"),
  seek: (positionMs: number) =>
    invoke<PlayerState>("seek", { positionMs }),
  setVolume: (volumePercent: number) =>
    invoke<PlayerState>("set_volume", { volumePercent }),
  switchSource: (source: MusicSource) =>
    invoke<PlayerState>("switch_source", { source }),
  playSoundcloudTrack: (track: Track) =>
    invoke<PlayerState>("play_soundcloud_track", { track }),
  fetchSoundcloudAudio: (trackId: string) =>
    invoke<SoundCloudAudioStream>("fetch_soundcloud_audio", { trackId }),
  getCachedSoundcloudAudio: (trackId: string) =>
    invoke<string | null>("get_cached_soundcloud_audio", { trackId }),
  prefetchSoundcloudNext: (trackId: string) =>
    invoke<void>("prefetch_soundcloud_next", { trackId }),
  stepSoundcloudQueue: (forward: boolean) =>
    invoke<Track | null>("step_soundcloud_queue", { forward }),
  setSoundcloudQueue: (tracks: Track[]) =>
    invoke<void>("set_soundcloud_queue", { tracks }),

  getAuthStatus: () => invoke<AuthStatus>("get_auth_status"),
  startSpotifyAuth: (clientId: string) =>
    invoke<AuthStatus>("start_spotify_auth", { clientId }),
  saveSoundcloudToken: (oauthToken: string | null) =>
    invoke<AuthStatus>("save_soundcloud_token", { oauthToken }),
  logoutProvider: (source: MusicSource) =>
    invoke<AuthStatus>("logout_provider", { source }),

  getPlaylists: (source: MusicSource) =>
    invoke<PlaylistSummary[]>("get_playlists", { source }),
  startSync: (request: SyncRequest) =>
    invoke<string>("start_sync", { request }),
  getSyncMappings: () => invoke<TrackMapping[]>("get_sync_mappings"),

  getLyrics: (
    trackId: string | null,
    title: string,
    artist: string,
    durationMs: number
  ) => invoke<SyncedLyrics>("get_lyrics", { trackId, title, artist, durationMs }),
  transcribeLyricsWhisper: (trackId: string) =>
    invoke<SyncedLyrics>("transcribe_lyrics_whisper", { trackId }),
  saveGroqApiKey: (apiKey: string | null) =>
    invoke<boolean>("save_groq_api_key", { apiKey }),
  hasGroqApiKey: () => invoke<boolean>("has_groq_api_key"),
  searchLyricsManual: (query: string) =>
    invoke<LyricSearchCandidate[]>("search_lyrics_manual", { query }),
  saveCustomLyrics: (
    trackId: string,
    lyrics: SyncedLyrics,
    offsetMs: number
  ) => invoke<void>("save_custom_lyrics", { trackId, lyrics, offsetMs }),
  saveLyricOffset: (trackId: string, offsetMs: number) =>
    invoke<void>("save_lyric_offset", { trackId, offsetMs }),
  getRelatedSoundcloudTracks: (trackId: string) =>
    invoke<Track[]>("get_related_soundcloud_tracks", { trackId }),
  recordPlayHistory: (track: Track) =>
    invoke<void>("record_play_history", { track }),
  getPlayHistory: (limit: number) =>
    invoke<Track[]>("get_play_history", { limit }),
  resolveSoundcloudUrl: (url: string) =>
    invoke<Track>("resolve_soundcloud_url", { url }),
  importPlaylistFromUrl: (url: string) =>
    invoke<ImportedPlaylistResult>("import_playlist_from_url", { url }),
  importSoundcloudDailyDrops: () =>
    invoke<ImportedPlaylistResult>("import_soundcloud_daily_drops"),
  listLocalPlaylists: () => invoke<LocalPlaylist[]>("list_local_playlists"),
  getLocalPlaylistTracks: (playlistId: string) =>
    invoke<Track[]>("get_local_playlist_tracks", { playlistId }),
  deleteLocalPlaylist: (playlistId: string) =>
    invoke<LocalPlaylist[]>("delete_local_playlist", { playlistId }),
  toggleLocalLike: (track: Track) =>
    invoke<boolean>("toggle_local_like", { track }),
  isTrackLiked: (trackId: string) =>
    invoke<boolean>("is_track_liked", { trackId }),
  searchAll: (query: string) =>
    invoke<SearchResults>("search_all", { query }),
  playTrack: (track: Track) => invoke<PlayerState>("play_track", { track }),
  toggleLike: () => invoke<PlayerState>("toggle_like"),
  getQueue: () => invoke<QueueState>("get_queue"),
  smartFallbackSwitch: () => invoke<PlayerState>("smart_fallback_switch"),

  getUnmatchedTracks: () => invoke<UnmatchedTrackItem[]>("get_unmatched_tracks"),
  resolveManualMatch: (itemId: string, chosenTrack: Track) =>
    invoke<UnmatchedTrackItem[]>("resolve_manual_match", {
      itemId,
      chosenTrack,
    }),
  listAutoSyncRules: () => invoke<AutoSyncRule[]>("list_auto_sync_rules"),
  saveAutoSyncRule: (rule: AutoSyncRule) =>
    invoke<AutoSyncRule[]>("save_auto_sync_rule", { rule }),
  deleteAutoSyncRule: (id: string) =>
    invoke<AutoSyncRule[]>("delete_auto_sync_rule", { id }),
};
