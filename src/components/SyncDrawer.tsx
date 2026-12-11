import React, { useEffect, useState } from "react";
import { motion } from "framer-motion";
import {
  ipc,
  isTauriRuntime,
  type AutoSyncRule,
  type PlaylistSummary,
  type SyncDirection,
  type SyncProgressEvent,
  type Track,
  type UnmatchedTrackItem,
} from "../types/ipc";
import { SoundCloudIcon, SpotifyIcon, SwapIcon, SyncIcon } from "./Icons";

type SyncSubTab = "manual" | "auto" | "review";

interface SyncDrawerProps {
  syncProgress: SyncProgressEvent | null;
  spotifyConnected: boolean;
  soundcloudConnected: boolean;
  onOpenAuth: () => void;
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
}) => {
  const [subTab, setSubTab] = useState<SyncSubTab>("manual");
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
      return;
    }

    let cancelled = false;
    const load = async () => {
      setLoading(true);
      setError(null);
      try {
        const [sp, sc, rules, pending] = await Promise.all([
          spotifyConnected ? ipc.getPlaylists("spotify").catch(() => []) : [],
          soundcloudConnected
            ? ipc.getPlaylists("soundcloud").catch(() => [])
            : [],
          ipc.listAutoSyncRules().catch(() => []),
          ipc.getUnmatchedTracks().catch(() => []),
        ]);
        if (!cancelled) {
          setSpotifyPlaylists(sp);
          setSoundcloudPlaylists(sc);
          setAutoRules(rules);
          setUnmatched(pending);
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
              ["manual", "Sync Now"],
              ["auto", `Auto (${autoRules.length})`],
              ["review", `Review (${unmatched.length})`],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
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

        {subTab !== "review" && (
          <button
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
