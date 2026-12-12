import React, { useEffect, useState } from "react";
import { motion } from "framer-motion";
import {
  ipc,
  isTauriRuntime,
  type AutoSyncRule,
  type LocalPlaylist,
  type PlaylistSummary,
  type SyncDirection,
  type SyncProgressEvent,
  type Track,
  type UnmatchedTrackItem,
} from "../types/ipc";
import {
  PlayIcon,
  SoundCloudIcon,
  SpotifyIcon,
  SwapIcon,
  SyncIcon,
} from "./Icons";

type SyncSubTab = "import" | "manual" | "auto" | "review";

export interface SyncDrawerProps {
  syncProgress: SyncProgressEvent | null;
  spotifyConnected: boolean;
  soundcloudConnected: boolean;
  onOpenAuth: () => void;
  onPlayTrack?: (track: Track) => void;
}

const DEMO_UNMATCHED: UnmatchedTrackItem[] = [
  {
    id: "demo-unmatched-1",
    source_track: {
      id: "sp-rare-1",
      source: "spotify",
      title: "Resonance (Slowed + Reverb)",
      artist: "HOME",
      album: null,
      duration_ms: 212_000,
      cover_url: null,
      isrc: null,
      stream_url: null,
      external_url: null,
    },
    target_source: "soundcloud",
    target_playlist_id: "sc-pl-1",
    candidates: [
      {
        id: "sc-cand-1",
        source: "soundcloud",
        title: "HOME - Resonance (Slowed Version)",
        artist: "SynthVault",
        album: null,
        duration_ms: 215_000,
        cover_url: null,
        isrc: null,
        stream_url: null,
        external_url: null,
      },
      {
        id: "sc-cand-2",
        source: "soundcloud",
        title: "Resonance [Night Drive Edit]",
        artist: "RetroWave",
        album: null,
        duration_ms: 209_000,
        cover_url: null,
        isrc: null,
        stream_url: null,
        external_url: null,
      },
    ],
  },
];

export const SyncDrawer: React.FC<SyncDrawerProps> = ({
  syncProgress,
  spotifyConnected,
  soundcloudConnected,
  onOpenAuth,
  onPlayTrack,
}) => {
  const [subTab, setSubTab] = useState<SyncSubTab>("import");
  const [importUrl, setImportUrl] = useState("");
  const [importing, setImporting] = useState(false);
  const [importError, setImportError] = useState<string | null>(null);
  const [localPlaylists, setLocalPlaylists] = useState<LocalPlaylist[]>([]);
  const [playingPlaylistId, setPlayingPlaylistId] = useState<string | null>(
    null
  );
  const [direction, setDirection] = useState<SyncDirection>(
    "spotify_to_soundcloud"
  );
  const [spotifyPlaylists, setSpotifyPlaylists] = useState<PlaylistSummary[]>(
    []
  );
  const [soundcloudPlaylists, setSoundcloudPlaylists] = useState<
    PlaylistSummary[]
  >([]);
  const [sourcePlaylistId, setSourcePlaylistId] = useState("");
  const [targetPlaylistId, setTargetPlaylistId] = useState("");
  const [intervalMinutes, setIntervalMinutes] = useState(30);
  const [autoRules, setAutoRules] = useState<AutoSyncRule[]>([]);
  const [unmatched, setUnmatched] = useState<UnmatchedTrackItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [demoProgress, setDemoProgress] = useState<SyncProgressEvent | null>(
    null
  );

  const activeProgress = syncProgress ?? demoProgress;

  const sourceList =
    direction === "spotify_to_soundcloud"
      ? spotifyPlaylists
      : soundcloudPlaylists;
  const targetList =
    direction === "spotify_to_soundcloud"
      ? soundcloudPlaylists
      : spotifyPlaylists;

  useEffect(() => {
    if (!isTauriRuntime()) {
      setSpotifyPlaylists([
        {
          id: "sp-pl-1",
          source: "spotify",
          name: "Late Night Synthwave",
          track_count: 18,
          cover_url: null,
        },
        {
          id: "sp-pl-2",
          source: "spotify",
          name: "Deep Focus Coding",
          track_count: 42,
          cover_url: null,
        },
      ]);
      setSoundcloudPlaylists([
        {
          id: "sc-pl-1",
          source: "soundcloud",
          name: "SC Favorites & Remixes",
          track_count: 24,
          cover_url: null,
        },
        {
          id: "sc-pl-2",
          source: "soundcloud",
          name: "Midnight Drive Mix",
          track_count: 15,
          cover_url: null,
        },
      ]);
      setUnmatched(DEMO_UNMATCHED);
      setAutoRules([
        {
          id: "rule-demo-1",
          direction: "spotify_to_soundcloud",
          source_playlist_id: "sp-pl-1",
          target_playlist_id: "sc-pl-1",
          interval_minutes: 30,
          enabled: true,
          last_run_at: null,
        },
      ]);
      setLocalPlaylists([
        {
          id: "local-demo-1",
          name: "Chill Night Coding",
          source_url: "https://open.spotify.com/playlist/demo",
          track_count: 14,
          cover_url: null,
          created_at: new Date().toISOString(),
        },
      ]);
      return;
    }

    let cancelled = false;
    const load = async () => {
      setLoading(true);
      setError(null);
      try {
        const [sp, sc, rules, pending, locals] = await Promise.all([
          spotifyConnected ? ipc.getPlaylists("spotify").catch(() => []) : [],
          soundcloudConnected
            ? ipc.getPlaylists("soundcloud").catch(() => [])
            : [],
          ipc.listAutoSyncRules().catch(() => []),
          ipc.getUnmatchedTracks().catch(() => []),
          ipc.listLocalPlaylists().catch(() => []),
        ]);
        if (!cancelled) {
          setSpotifyPlaylists(sp);
          setSoundcloudPlaylists(sc);
          setAutoRules(rules);
          setUnmatched(pending);
          setLocalPlaylists(locals);
        }
      } catch (err) {
        if (!cancelled) setError(String(err));
      } finally {
        if (!cancelled) setLoading(false);
      }
    };

    void load();
    return () => {
      cancelled = true;
    };
  }, [spotifyConnected, soundcloudConnected]);

  useEffect(() => {
    setSourcePlaylistId(sourceList[0]?.id ?? "");
    setTargetPlaylistId(targetList[0]?.id ?? "");
  }, [direction, spotifyPlaylists, soundcloudPlaylists]);

  const handleFlip = () => {
    setDirection((prev) =>
      prev === "spotify_to_soundcloud"
        ? "soundcloud_to_spotify"
        : "spotify_to_soundcloud"
    );
  };

  const handleStartSync = async () => {
    if (!sourcePlaylistId || !targetPlaylistId) return;
    setError(null);

    if (!isTauriRuntime()) {
      const demoTracks = [
        "The Weeknd - Blinding Lights (ISRC Match)",
        "M83 - Midnight City (Fuzzy 96%)",
        "Kavinsky - Nightcall (Cached SQLite)",
        "Daft Punk - Instant Crush (Fuzzy 93%)",
        "HOME - Resonance (Needs Review)",
      ];
      let step = 0;
      const timer = window.setInterval(() => {
        step += 1;
        const done = step >= demoTracks.length;
        setDemoProgress({
          job_id: "demo-sync",
          status: done ? "completed" : "running",
          total: demoTracks.length,
          processed: step,
          matched: Math.min(3, step),
          skipped: step >= 3 ? 1 : 0,
          failed: done ? 1 : 0,
          current_track: done ? null : demoTracks[step - 1],
          message: done
            ? "Sync complete: 3 matched, 1 cached, 1 needs review"
            : `Matching ${step}/${demoTracks.length}`,
        });
        if (done) window.clearInterval(timer);
      }, 600);
      return;
    }

    try {
      await ipc.startSync({
        direction,
        source_playlist_id: sourcePlaylistId,
        target_playlist_id: targetPlaylistId,
      });
    } catch (err) {
      setError(String(err));
    }
  };

  const handleSaveAutoRule = async () => {
    if (!sourcePlaylistId || !targetPlaylistId) return;
    const rule: AutoSyncRule = {
      id: `${direction}:${sourcePlaylistId}:${targetPlaylistId}`,
      direction,
      source_playlist_id: sourcePlaylistId,
      target_playlist_id: targetPlaylistId,
      interval_minutes: intervalMinutes,
      enabled: true,
      last_run_at: null,
    };
    if (!isTauriRuntime()) {
      setAutoRules((prev) => [
        ...prev.filter((r) => r.id !== rule.id),
        rule,
      ]);
      return;
    }
    const updated = await ipc.saveAutoSyncRule(rule);
    setAutoRules(updated);
  };

  const handleDeleteRule = async (id: string) => {
    if (!isTauriRuntime()) {
      setAutoRules((prev) => prev.filter((r) => r.id !== id));
      return;
    }
    const updated = await ipc.deleteAutoSyncRule(id);
    setAutoRules(updated);
  };

  const handleResolveManual = async (itemId: string, candidate: Track) => {
    if (!isTauriRuntime()) {
      setUnmatched((prev) => prev.filter((i) => i.id !== itemId));
      return;
    }
    const remaining = await ipc.resolveManualMatch(itemId, candidate);
    setUnmatched(remaining);
  };

  const handleImportPlaylist = async (e: React.FormEvent) => {
    e.preventDefault();
    const url = importUrl.trim();
    if (!url) return;
    setImportError(null);

    if (!isTauriRuntime()) {
      const demoPl: LocalPlaylist = {
        id: `local-${Date.now()}`,
        name: url.includes("spotify.com")
          ? "Imported Spotify Mix"
          : "Imported SoundCloud Set",
        source_url: url,
        track_count: 12,
        cover_url: null,
        created_at: new Date().toISOString(),
      };
      setLocalPlaylists((prev) => [demoPl, ...prev]);
      setImportUrl("");
      return;
    }

    setImporting(true);
    try {
      const res = await ipc.importPlaylistFromUrl(url);
      setLocalPlaylists((prev) => [
        res.playlist,
        ...prev.filter((p) => p.id !== res.playlist.id),
      ]);
      setImportUrl("");
    } catch (err) {
      setImportError(err instanceof Error ? err.message : String(err));
    } finally {
      setImporting(false);
    }
  };

  const handleImportDailyDrops = async () => {
    if (importing) return;
    setImporting(true);
    setImportError(null);
    try {
      const res = await ipc.importSoundcloudDailyDrops();
      setLocalPlaylists((prev) => [
        res.playlist,
        ...prev.filter((p) => p.id !== res.playlist.id),
      ]);
      if (res.tracks.length > 0 && onPlayTrack) {
        await ipc.setSoundcloudQueue(res.tracks);
        onPlayTrack(res.tracks[0]);
      }
    } catch (err) {
      setImportError(err instanceof Error ? err.message : String(err));
    } finally {
      setImporting(false);
    }
  };

  const handlePlayLocalPlaylist = async (playlist: LocalPlaylist) => {
    if (!onPlayTrack) return;
    setImportError(null);

    if (!isTauriRuntime()) {
      onPlayTrack(DEMO_UNMATCHED[0].candidates[0]);
      return;
    }

    setPlayingPlaylistId(playlist.id);
    try {
      const tracks = await ipc.getLocalPlaylistTracks(playlist.id);
      if (tracks.length === 0) {
        setImportError("Playlist này chưa có bài hát nào.");
        return;
      }
      await ipc.setSoundcloudQueue(tracks);
      onPlayTrack(tracks[0]);
    } catch (err) {
      setImportError(err instanceof Error ? err.message : String(err));
    } finally {
      setPlayingPlaylistId(null);
    }
  };

  const handleDeleteLocalPlaylist = async (playlistId: string) => {
    setImportError(null);
    if (!isTauriRuntime()) {
      setLocalPlaylists((prev) => prev.filter((p) => p.id !== playlistId));
      return;
    }
    try {
      const remaining = await ipc.deleteLocalPlaylist(playlistId);
      setLocalPlaylists(remaining);
    } catch (err) {
      setImportError(err instanceof Error ? err.message : String(err));
    }
  };

  const isRunning = activeProgress?.status === "running";
  const pct =
    activeProgress && activeProgress.total > 0
      ? Math.round((activeProgress.processed / activeProgress.total) * 100)
      : 0;

  return (
    <motion.div
      initial={{ opacity: 0, y: -6 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, y: -6 }}
      transition={{ duration: 0.2 }}
      className="mt-2.5 pt-2.5 border-t border-white/10 text-xs text-zinc-200 space-y-2 h-[195px] flex flex-col"
    >
      {/* Sub-navigation tabs */}
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-1 bg-white/[0.04] p-0.5 rounded-lg border border-white/10">
          {(
            [
              ["import", "Import URL"],
              ["manual", "Sync Now"],
              ["auto", `Auto (${autoRules.length})`],
              ["review", `Review (${unmatched.length})`],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              onClick={() => setSubTab(id)}
              className={`px-2 py-0.5 rounded-md text-[10px] font-medium transition ${
                subTab === id
                  ? "bg-white text-black"
                  : "text-zinc-400 hover:text-white"
              }`}
            >
              {label}
            </button>
          ))}
        </div>

        {subTab !== "review" && subTab !== "import" && (
          <button
            type="button"
            onClick={handleFlip}
            disabled={isRunning}
            className="flex items-center gap-1 px-2 py-0.5 rounded-full bg-white/5 hover:bg-white/10 text-[10px] text-zinc-300 transition disabled:opacity-40"
          >
            {direction === "spotify_to_soundcloud" ? (
              <SpotifyIcon className="w-3 h-3 text-spotify" />
            ) : (
              <SoundCloudIcon className="w-3 h-3 text-soundcloud" />
            )}
            <SwapIcon className="w-2.5 h-2.5" />
            {direction === "spotify_to_soundcloud" ? (
              <SoundCloudIcon className="w-3 h-3 text-soundcloud" />
            ) : (
              <SpotifyIcon className="w-3 h-3 text-spotify" />
            )}
          </button>
        )}
      </div>

      {/* TAB 0: Import Playlist from URL (zero login required) */}
      {subTab === "import" && (
        <div className="space-y-2 flex-1 flex flex-col min-h-0">
          <form
            onSubmit={handleImportPlaylist}
            className="flex items-center gap-1.5"
          >
            <input
              type="text"
              value={importUrl}
              onChange={(e) => setImportUrl(e.target.value)}
              placeholder="Paste Spotify or SoundCloud playlist URL..."
              className="flex-1 rounded-lg bg-zinc-900/90 border border-white/10 px-2.5 py-1 text-[11px] text-white placeholder:text-zinc-500 focus:outline-none focus:border-white/30"
            />
            <button
              type="submit"
              disabled={importing || !importUrl.trim()}
              className="px-2.5 py-1 rounded-lg bg-white text-black text-[10px] font-semibold hover:bg-zinc-200 transition disabled:opacity-40 shrink-0"
            >
              {importing ? "..." : "Import"}
            </button>
            <button
              type="button"
              disabled={importing}
              onClick={() => void handleImportDailyDrops()}
              title="Nhập nhanh SoundCloud Daily Drops của tài khoản bạn"
              className="px-2 py-1 rounded-lg bg-soundcloud/20 border border-soundcloud/40 text-soundcloud text-[10px] font-semibold hover:bg-soundcloud/30 transition disabled:opacity-40 shrink-0"
            >
              Daily Drops
            </button>
          </form>

          {importError && (
            <p
              className="text-[10px] text-rose-400 truncate"
              title={importError}
            >
              {importError}
            </p>
          )}

          <div className="flex-1 overflow-y-auto space-y-1 pr-1">
            {localPlaylists.length === 0 ? (
              <p className="text-[11px] text-zinc-500 text-center py-5">
                Dán link playlist Spotify hoặc SoundCloud để lưu & phát ngay —
                không cần đăng nhập!
              </p>
            ) : (
              localPlaylists.map((pl) => (
                <div
                  key={pl.id}
                  className="flex items-center justify-between gap-2 px-2 py-1.5 rounded-lg bg-white/[0.04] border border-white/10 hover:bg-white/[0.07] transition"
                >
                  <div className="flex items-center gap-2 min-w-0">
                    {pl.source_url?.includes("spotify.com") ? (
                      <SpotifyIcon className="w-3.5 h-3.5 text-spotify shrink-0" />
                    ) : (
                      <SoundCloudIcon className="w-3.5 h-3.5 text-soundcloud shrink-0" />
                    )}
                    <div className="min-w-0">
                      <p className="text-[11px] font-medium text-zinc-100 truncate">
                        {pl.name}
                      </p>
                      <p className="text-[9px] text-zinc-400">
                        {pl.track_count} tracks
                      </p>
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      type="button"
                      disabled={playingPlaylistId === pl.id || !onPlayTrack}
                      onClick={() => void handlePlayLocalPlaylist(pl)}
                      className="flex items-center gap-1 px-2 py-0.5 rounded-md bg-white text-black text-[10px] font-semibold hover:bg-zinc-200 transition disabled:opacity-40"
                    >
                      <PlayIcon className="w-2.5 h-2.5" />
                      {playingPlaylistId === pl.id ? "..." : "Play"}
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleDeleteLocalPlaylist(pl.id)}
                      className="px-1.5 py-0.5 rounded-md text-[10px] text-rose-400 hover:bg-rose-500/15 transition"
                    >
                      Delete
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      )}

      {/* TAB 1: Manual Sync */}
      {subTab === "manual" && (
        <div className="space-y-2 flex-1 flex flex-col justify-between">
          {!spotifyConnected || !soundcloudConnected ? (
            <div className="rounded-xl bg-white/[0.04] border border-white/10 p-2.5 flex items-center justify-between">
              <span className="text-[11px] text-zinc-400">
                Connect both Spotify & SoundCloud to sync.
              </span>
              <button
                onClick={onOpenAuth}
                className="px-2.5 py-1 rounded-lg bg-white text-black font-semibold text-[11px]"
              >
                Connect
              </button>
            </div>
          ) : (
            <div className="grid grid-cols-2 gap-2">
              <select
                value={sourcePlaylistId}
                onChange={(e) => setSourcePlaylistId(e.target.value)}
                disabled={loading || isRunning}
                className="w-full rounded-lg bg-zinc-900/90 border border-white/10 px-2 py-1 text-[11px] text-zinc-100 focus:outline-none"
              >
                {sourceList.map((pl) => (
                  <option key={pl.id} value={pl.id}>
                    {pl.name} ({pl.track_count})
                  </option>
                ))}
              </select>
              <select
                value={targetPlaylistId}
                onChange={(e) => setTargetPlaylistId(e.target.value)}
                disabled={loading || isRunning}
                className="w-full rounded-lg bg-zinc-900/90 border border-white/10 px-2 py-1 text-[11px] text-zinc-100 focus:outline-none"
              >
                {targetList.map((pl) => (
                  <option key={pl.id} value={pl.id}>
                    {pl.name} ({pl.track_count})
                  </option>
                ))}
              </select>
            </div>
          )}

          {activeProgress && (
            <div className="rounded-xl bg-white/[0.04] border border-white/10 p-2 space-y-1">
              <div className="flex items-center justify-between text-[10px]">
                <span className="truncate text-zinc-300 max-w-[260px]">
                  {activeProgress.current_track ?? activeProgress.message}
                </span>
                <span className="font-mono text-zinc-400">{pct}%</span>
              </div>
              <div className="h-1.5 w-full rounded-full bg-white/10 overflow-hidden">
                <motion.div
                  className="h-full rounded-full bg-gradient-to-r from-spotify to-soundcloud"
                  animate={{ width: `${pct}%` }}
                  transition={{ duration: 0.25 }}
                />
              </div>
              <div className="flex items-center justify-between text-[10px] text-zinc-400">
                <span className="text-emerald-400">
                  Matched: {activeProgress.matched}
                </span>
                <span className="text-sky-400">
                  Cached: {activeProgress.skipped}
                </span>
                <span className="text-amber-400">
                  Review: {activeProgress.failed}
                </span>
              </div>
            </div>
          )}

          {error && <p className="text-[10px] text-rose-400 truncate">{error}</p>}

          <div className="flex justify-end">
            <button
              onClick={handleStartSync}
              disabled={
                isRunning ||
                !spotifyConnected ||
                !soundcloudConnected ||
                !sourcePlaylistId ||
                !targetPlaylistId
              }
              className="flex items-center gap-1.5 px-3 py-1 rounded-full bg-white text-black font-semibold text-[11px] hover:bg-zinc-200 transition disabled:opacity-40"
            >
              <SyncIcon className={`w-3 h-3 ${isRunning ? "animate-spin" : ""}`} />
              {isRunning ? "Syncing..." : "Start Sync"}
            </button>
          </div>
        </div>
      )}

      {/* TAB 2: Auto-Sync Scheduler */}
      {subTab === "auto" && (
        <div className="space-y-2 flex-1 overflow-y-auto pr-1">
          <div className="flex items-center gap-1.5">
            <select
              value={intervalMinutes}
              onChange={(e) => setIntervalMinutes(Number(e.target.value))}
              className="rounded-lg bg-zinc-900 border border-white/10 px-2 py-1 text-[11px] text-zinc-100"
            >
              <option value={15}>Every 15 min</option>
              <option value={30}>Every 30 min</option>
              <option value={60}>Every 1 hour</option>
              <option value={1440}>Daily</option>
            </select>
            <button
              onClick={handleSaveAutoRule}
              disabled={!sourcePlaylistId || !targetPlaylistId}
              className="px-2.5 py-1 rounded-lg bg-white text-black font-semibold text-[11px] hover:bg-zinc-200 transition disabled:opacity-40"
            >
              + Add Auto-Sync
            </button>
          </div>

          <div className="space-y-1">
            {autoRules.length === 0 ? (
              <p className="text-[11px] text-zinc-500 text-center py-4">
                No scheduled background sync rules yet.
              </p>
            ) : (
              autoRules.map((rule) => (
                <div
                  key={rule.id}
                  className="flex items-center justify-between px-2.5 py-1.5 rounded-lg bg-white/[0.04] border border-white/10 text-[10px]"
                >
                  <div className="truncate">
                    <span className="text-zinc-200 font-medium">
                      {rule.direction === "spotify_to_soundcloud"
                        ? "Spotify → SC"
                        : "SC → Spotify"}
                    </span>
                    <span className="text-zinc-400 ml-2">
                      every {rule.interval_minutes}m
                    </span>
                  </div>
                  <button
                    onClick={() => void handleDeleteRule(rule.id)}
                    className="text-rose-400 hover:text-rose-300"
                  >
                    Remove
                  </button>
                </div>
              ))
            )}
          </div>
        </div>
      )}

      {/* TAB 3: Manual Match Picker */}
      {subTab === "review" && (
        <div className="flex-1 overflow-y-auto space-y-2 pr-1">
          {unmatched.length === 0 ? (
            <p className="text-[11px] text-emerald-400 text-center py-8">
              All tracks matched cleanly — nothing to review!
            </p>
          ) : (
            unmatched.map((item) => (
              <div
                key={item.id}
                className="rounded-xl bg-white/[0.04] border border-white/10 p-2 space-y-1.5"
              >
                <p className="text-[11px] font-semibold text-white truncate">
                  {item.source_track.title}{" "}
                  <span className="text-zinc-400 font-normal">
                    — {item.source_track.artist}
                  </span>
                </p>
                <div className="space-y-1">
                  {item.candidates.map((cand) => (
                    <button
                      key={cand.id}
                      onClick={() => void handleResolveManual(item.id, cand)}
                      className="w-full flex items-center justify-between px-2 py-1 rounded-md bg-zinc-900/80 hover:bg-white/15 text-left transition"
                    >
                      <span className="truncate text-[10px] text-zinc-200">
                        {cand.title} · {cand.artist}
                      </span>
                      <span className="text-[10px] text-emerald-400 shrink-0 ml-2">
                        Pick
                      </span>
                    </button>
                  ))}
                </div>
              </div>
            ))
          )}
        </div>
      )}
    </motion.div>
  );
};
