import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { useIslandController } from "../hooks/useIslandController";
import { extractDominantColor } from "../utils/dominantColor";
import { AudioVisualizer } from "./AudioVisualizer";
import { AuthPanel } from "./AuthPanel";
import {
  CollapseIcon,
  HeartIcon,
  LyricsIcon,
  MusicNoteIcon,
  NextIcon,
  PauseIcon,
  PlayIcon,
  PrevIcon,
  QueueIcon,
  SearchIcon,
  SettingsIcon,
  SoundCloudIcon,
  SparklesIcon,
  SpotifyIcon,
  SyncIcon,
  VolumeIcon,
} from "./Icons";
import { LyricsPanel } from "./LyricsPanel";
import { QueuePanel } from "./QueuePanel";
import { QuickSearchPanel } from "./QuickSearchPanel";
import { SyncDrawer } from "./SyncDrawer";

type DrawerMode = "none" | "lyrics" | "search" | "queue" | "sync" | "auth";

const SPRING = {
  type: "spring" as const,
  stiffness: 420,
  damping: 32,
  mass: 0.8,
};

function formatTime(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const min = Math.floor(totalSec / 60);
  const sec = totalSec % 60;
  return `${min}:${sec.toString().padStart(2, "0")}`;
}

function formatClock(date: Date, withSeconds = false): string {
  const hh = date.getHours().toString().padStart(2, "0");
  const mm = date.getMinutes().toString().padStart(2, "0");
  if (!withSeconds) return `${hh}:${mm}`;
  const ss = date.getSeconds().toString().padStart(2, "0");
  return `${hh}:${mm}:${ss}`;
}

function formatDateLabel(date: Date): string {
  const days = ["CN", "T2", "T3", "T4", "T5", "T6", "T7"];
  const d = date.getDate().toString().padStart(2, "0");
  const m = (date.getMonth() + 1).toString().padStart(2, "0");
  return `${days[date.getDay()]}, ${d}/${m}/${date.getFullYear()}`;
}

export const DynamicIsland: React.FC = () => {
  const {
    playerState,
    syncProgress,
    isHovered,
    isPeeking,
    setIsHovered,
    reportBounds,
    togglePlay,
    nextTrack,
    prevTrack,
    seek,
    setVolume,
    switchSource,
    applyAuthStatus,
    toggleLike,
    playTrack,
    smartFallbackSwitch,
  } = useIslandController();

  const [drawer, setDrawer] = useState<DrawerMode>("none");
  const [showVolume, setShowVolume] = useState(false);
  const [forceCollapsed, setForceCollapsed] = useState(false);
  const [accentRgb, setAccentRgb] = useState("29, 185, 84");
  const [now, setNow] = useState(() => new Date());
  const [customAvatars, setCustomAvatars] = useState<Record<string, string>>(
    () => {
      try {
        return JSON.parse(localStorage.getItem("island_custom_avatars") || "{}");
      } catch {
        return {};
      }
    }
  );
  const pillRef = useRef<HTMLDivElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const isExpanded = !forceCollapsed && (isHovered || isPeeking || drawer !== "none");
  const track = playerState.track;
  const isSpotify = playerState.active_source === "spotify";
  const activeCoverUrl =
    (track?.id ? customAvatars[track.id] : undefined) ?? track?.cover_url ?? null;

  // Live 1-second desktop clock & date
  useEffect(() => {
    const id = window.setInterval(() => setNow(new Date()), 1000);
    return () => window.clearInterval(id);
  }, []);

  const handleAvatarUpload = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file || !track) return;
    const reader = new FileReader();
    reader.onload = () => {
      const dataUrl = typeof reader.result === "string" ? reader.result : null;
      if (!dataUrl) return;
      setCustomAvatars((prev) => {
        const next = { ...prev, [track.id]: dataUrl };
        try {
          localStorage.setItem("island_custom_avatars", JSON.stringify(next));
        } catch {
          // ignore quota error
        }
        return next;
      });
    };
    reader.readAsDataURL(file);
    e.target.value = "";
  };

  const collapseNow = () => {
    setDrawer("none");
    setShowVolume(false);
    setIsHovered(false);
    setForceCollapsed(true);
  };

  // Collapse when clicking outside the pill or pressing Escape
  useEffect(() => {
    const handlePointerDown = (e: PointerEvent) => {
      if (pillRef.current && !pillRef.current.contains(e.target as Node)) {
        setDrawer("none");
        setShowVolume(false);
        setIsHovered(false);
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setDrawer("none");
        setShowVolume(false);
        setIsHovered(false);
        setForceCollapsed(true);
      }
    };
    window.addEventListener("pointerdown", handlePointerDown);
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("pointerdown", handlePointerDown);
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, [setIsHovered]);

  // Extract dominant color from album cover for ambient border glow
  useEffect(() => {
    let active = true;
    void extractDominantColor(
      activeCoverUrl,
      playerState.active_source
    ).then((rgb) => {
      if (active) setAccentRgb(rgb);
    });
    return () => {
      active = false;
    };
  }, [activeCoverUrl, playerState.active_source]);

  // Continuously sync exact DOM pill bounds to Rust click-through hit tester
  useEffect(() => {
    const el = pillRef.current;
    if (!el) return;

    const sendRect = () => {
      const rect = el.getBoundingClientRect();
      reportBounds({
        x: rect.left,
        y: rect.top,
        width: rect.width,
        height: rect.height,
      });
    };

    sendRect();
    const observer = new ResizeObserver(sendRect);
    observer.observe(el);
    return () => observer.disconnect();
  }, [reportBounds, isExpanded, drawer]);

  const targetWidth = isExpanded ? 430 : 265;
  const targetHeight = !isExpanded ? 36 : drawer === "none" ? 176 : 392;
  const targetRadius = isExpanded ? 28 : 999;

  const duration = track?.duration_ms ?? 0;
  const progressPct =
    duration > 0 ? Math.min(100, (playerState.progress_ms / duration) * 100) : 0;

  const handleSeekClick = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!duration) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const ratio = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
    void seek(ratio * duration);
  };

  const titleText = track?.title ?? (isSpotify ? "Spotify Ready" : "SoundCloud Ready");
  const artistText =
    track?.artist ??
    (playerState.spotify_connected || playerState.soundcloud_connected
      ? "Play a track to begin"
      : "Hover & connect account");
  const needsMarquee = titleText.length > 18;

  return (
    <div className="w-full h-full flex items-start justify-center pt-3 pointer-events-none">
      <motion.div
        ref={pillRef}
        onMouseEnter={() => {
          setForceCollapsed(false);
          setIsHovered(true);
        }}
        onMouseLeave={() => {
          setIsHovered(false);
          setShowVolume(false);
          setForceCollapsed(false);
        }}
        animate={{
          width: targetWidth,
          height: targetHeight,
          borderRadius: targetRadius,
        }}
        transition={SPRING}
        style={{
          boxShadow: isExpanded
            ? `0 18px 42px -12px rgba(0,0,0,0.85), 0 0 28px -4px rgba(${accentRgb}, 0.42), inset 0 0 0 1px rgba(${accentRgb}, 0.28)`
            : `0 8px 24px -6px rgba(0,0,0,0.8), 0 0 16px -4px rgba(${accentRgb}, 0.35), inset 0 0 0 1px rgba(255,255,255,0.1)`,
        }}
        className="pointer-events-auto relative overflow-hidden bg-island-bg/95 backdrop-blur-2xl text-white"
      >
        {/* Subtle ambient radial gradient wash */}
        <div
          className="pointer-events-none absolute inset-0 opacity-20 transition-colors duration-700"
          style={{
            background: `radial-gradient(circle at 20% 0%, rgba(${accentRgb}, 0.65), transparent 65%)`,
          }}
        />

        <AnimatePresence mode="wait" initial={false}>
          {!isExpanded ? (
            /* ==================== COMPACT (IDLE) STATE ==================== */
            <motion.div
              key="compact"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.14 }}
              className="relative z-10 h-full w-full px-2.5 flex items-center justify-between gap-2"
            >
              {/* Rotating mini thumbnail */}
              <div
                className={`w-6 h-6 rounded-full overflow-hidden shrink-0 bg-zinc-800 border border-white/15 flex items-center justify-center ${
                  playerState.is_playing ? "animate-spin-slow" : ""
                }`}
              >
                {activeCoverUrl ? (
                  <img
                    src={activeCoverUrl}
                    alt={titleText}
                    className="w-full h-full object-cover"
                  />
                ) : (
                  <MusicNoteIcon className="w-3 h-3 text-zinc-400" />
                )}
              </div>

              {/* Marquee track title */}
              <div className="flex-1 min-w-0 overflow-hidden">
                {needsMarquee ? (
                  <div className="flex whitespace-nowrap animate-marquee text-[11px] font-medium text-zinc-100">
                    <span className="pr-6">{titleText}</span>
                    <span className="pr-6">{titleText}</span>
                  </div>
                ) : (
                  <p className="truncate text-[11px] font-medium text-zinc-100 text-center">
                    {titleText}
                  </p>
                )}
              </div>

              {/* Compact live clock */}
              <span className="text-[10px] font-mono text-zinc-300 tabular-nums shrink-0 pl-1 border-l border-white/10">
                {formatClock(now)}
              </span>

              {/* Mini reactive visualizer */}
              <AudioVisualizer
                isPlaying={playerState.is_playing}
                accentRgb={accentRgb}
              />
            </motion.div>
          ) : (
            /* ==================== EXPANDED & DRAWER STATE ==================== */
            <motion.div
              key="expanded"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.16 }}
              className="relative z-10 h-full w-full p-3.5 flex flex-col justify-between"
            >
              {/* Top Status Bar: Live Clock & Date + Source Badge */}
              <div className="flex items-center justify-between mb-2 text-[10px] text-zinc-400">
                <div className="flex items-center gap-1.5 font-mono tabular-nums">
                  <span className="text-zinc-100 font-semibold">
                    {formatClock(now, true)}
                  </span>
                  <span className="text-zinc-600">•</span>
                  <span>{formatDateLabel(now)}</span>
                </div>
                <button
                  onClick={() =>
                    void switchSource(isSpotify ? "soundcloud" : "spotify")
                  }
                  title={`Switch to ${isSpotify ? "SoundCloud" : "Spotify"}`}
                  className={`shrink-0 flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] font-semibold transition border ${
                    isSpotify
                      ? "bg-spotify/15 text-spotify border-spotify/30 hover:bg-spotify/25"
                      : "bg-soundcloud/15 text-soundcloud border-soundcloud/30 hover:bg-soundcloud/25"
                  }`}
                >
                  {isSpotify ? (
                    <>
                      <SpotifyIcon className="w-3 h-3" />
                      <span>Spotify</span>
                    </>
                  ) : (
                    <>
                      <SoundCloudIcon className="w-3 h-3" />
                      <span>SoundCloud</span>
                    </>
                  )}
                </button>
              </div>

              {/* Track Row: Clickable Music Avatar + Metadata */}
              <div className="flex items-center gap-3">
                <input
                  ref={fileInputRef}
                  type="file"
                  accept="image/*"
                  onChange={handleAvatarUpload}
                  className="hidden"
                />
                <button
                  type="button"
                  onClick={() => fileInputRef.current?.click()}
                  title="Click to customize track avatar"
                  className="group relative w-14 h-14 rounded-2xl overflow-hidden shrink-0 bg-zinc-900 border border-white/15 flex items-center justify-center shadow-lg"
                  style={{
                    boxShadow: `0 6px 20px -4px rgba(${accentRgb}, 0.4)`,
                  }}
                >
                  {activeCoverUrl ? (
                    <img
                      src={activeCoverUrl}
                      alt={titleText}
                      className="w-full h-full object-cover"
                    />
                  ) : (
                    <MusicNoteIcon className="w-6 h-6 text-zinc-500" />
                  )}
                  <span className="absolute inset-0 bg-black/55 opacity-0 group-hover:opacity-100 transition flex items-center justify-center text-[9px] font-semibold text-white">
                    Đổi ảnh
                  </span>
                </button>

                <div className="flex-1 min-w-0">
                  <p className="truncate text-sm font-semibold text-white leading-tight">
                    {titleText}
                  </p>
                  <p className="truncate text-xs text-zinc-400 mt-0.5">
                    {artistText}
                  </p>

                  {playerState.error && (
                    <p className="truncate text-[10px] text-rose-400 mt-0.5">
                      {playerState.error}
                    </p>
                  )}
                </div>
              </div>

              {/* Progress / Seek Bar */}
              <div className="mt-2.5 space-y-1">
                <div
                  onClick={handleSeekClick}
                  className="group relative h-1.5 w-full rounded-full bg-white/10 cursor-pointer overflow-hidden"
                >
                  <div
                    className="h-full rounded-full transition-all duration-300"
                    style={{
                      width: `${progressPct}%`,
                      backgroundColor: `rgb(${accentRgb})`,
                    }}
                  />
                </div>
                <div className="flex items-center justify-between text-[10px] font-mono text-zinc-500">
                  <span>{formatTime(playerState.progress_ms)}</span>
                  <span>{formatTime(duration)}</span>
                </div>
              </div>

              {/* Bottom Controls Row */}
              <div className="mt-1 flex items-center justify-between">
                {/* Left: Like, Smart Fallback & Volume */}
                <div className="relative flex items-center gap-0.5">
                  <button
                    onClick={() => void toggleLike()}
                    className={`p-1.5 rounded-full transition ${
                      playerState.is_liked
                        ? "text-rose-500 hover:bg-rose-500/10"
                        : "text-zinc-400 hover:text-white hover:bg-white/10"
                    }`}
                    title={playerState.is_liked ? "Remove Like" : "Like Track"}
                  >
                    <HeartIcon
                      className="w-3.5 h-3.5"
                      filled={playerState.is_liked}
                    />
                  </button>
                  <button
                    onClick={() => void smartFallbackSwitch()}
                    className="p-1.5 rounded-full text-zinc-400 hover:text-amber-300 hover:bg-white/10 transition"
                    title="Smart Fallback: Play on other platform"
                  >
                    <SparklesIcon className="w-3.5 h-3.5" />
                  </button>
                  <button
                    onClick={() => setShowVolume((v) => !v)}
                    className="p-1.5 rounded-full text-zinc-400 hover:text-white hover:bg-white/10 transition"
                    title="Volume"
                  >
                    <VolumeIcon className="w-3.5 h-3.5" />
                  </button>
                  {showVolume && (
                    <input
                      type="range"
                      min={0}
                      max={100}
                      value={playerState.volume_percent}
                      onChange={(e) => void setVolume(Number(e.target.value))}
                      className="w-14 h-1 accent-white cursor-pointer"
                    />
                  )}
                </div>

                {/* Center: Prev / Play-Pause / Next */}
                <div className="flex items-center gap-1.5">
                  <button
                    onClick={() => void prevTrack()}
                    className="p-1.5 rounded-full text-zinc-300 hover:text-white hover:bg-white/10 transition"
                    title="Previous"
                  >
                    <PrevIcon className="w-4 h-4" />
                  </button>
                  <button
                    onClick={() => void togglePlay()}
                    className="w-8 h-8 rounded-full bg-white text-black flex items-center justify-center hover:scale-105 active:scale-95 transition shadow-md"
                    title={playerState.is_playing ? "Pause" : "Play"}
                  >
                    {playerState.is_playing ? (
                      <PauseIcon className="w-4 h-4" />
                    ) : (
                      <PlayIcon className="w-4 h-4 ml-0.5" />
                    )}
                  </button>
                  <button
                    onClick={() => void nextTrack()}
                    className="p-1.5 rounded-full text-zinc-300 hover:text-white hover:bg-white/10 transition"
                    title="Next"
                  >
                    <NextIcon className="w-4 h-4" />
                  </button>
                </div>

                {/* Right: Lyrics, Search, Queue, Sync, Auth & Collapse */}
                <div className="flex items-center gap-0.5">
                  <button
                    onClick={() =>
                      setDrawer((d) => (d === "lyrics" ? "none" : "lyrics"))
                    }
                    className={`p-1.5 rounded-full transition ${
                      drawer === "lyrics"
                        ? "bg-white text-black"
                        : "text-zinc-400 hover:text-white hover:bg-white/10"
                    }`}
                    title="Synced Lyrics"
                  >
                    <LyricsIcon className="w-3.5 h-3.5" />
                  </button>
                  <button
                    onClick={() =>
                      setDrawer((d) => (d === "search" ? "none" : "search"))
                    }
                    className={`p-1.5 rounded-full transition ${
                      drawer === "search"
                        ? "bg-white text-black"
                        : "text-zinc-400 hover:text-white hover:bg-white/10"
                    }`}
                    title="Quick Search"
                  >
                    <SearchIcon className="w-3.5 h-3.5" />
                  </button>
                  <button
                    onClick={() =>
                      setDrawer((d) => (d === "queue" ? "none" : "queue"))
                    }
                    className={`p-1.5 rounded-full transition ${
                      drawer === "queue"
                        ? "bg-white text-black"
                        : "text-zinc-400 hover:text-white hover:bg-white/10"
                    }`}
                    title="Up Next Queue"
                  >
                    <QueueIcon className="w-3.5 h-3.5" />
                  </button>
                  <button
                    onClick={() =>
                      setDrawer((d) => (d === "sync" ? "none" : "sync"))
                    }
                    className={`p-1.5 rounded-full transition ${
                      drawer === "sync"
                        ? "bg-white text-black"
                        : "text-zinc-400 hover:text-white hover:bg-white/10"
                    }`}
                    title="Cross-Platform Sync"
                  >
                    <SyncIcon className="w-3.5 h-3.5" />
                  </button>
                  <button
                    onClick={() =>
                      setDrawer((d) => (d === "auth" ? "none" : "auth"))
                    }
                    className={`p-1.5 rounded-full transition ${
                      drawer === "auth"
                        ? "bg-white text-black"
                        : "text-zinc-400 hover:text-white hover:bg-white/10"
                    }`}
                    title="Connect Accounts"
                  >
                    <SettingsIcon className="w-3.5 h-3.5" />
                  </button>
                  <button
                    onClick={collapseNow}
                    className="p-1.5 rounded-full text-zinc-400 hover:text-white hover:bg-white/10 transition"
                    title="Collapse to Pill (Esc)"
                  >
                    <CollapseIcon className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>

              {/* Expandable Drawer Panels */}
              <AnimatePresence mode="wait">
                {drawer === "lyrics" && (
                  <LyricsPanel
                    key="lyrics-panel"
                    track={track}
                    progressMs={playerState.progress_ms}
                    accentRgb={accentRgb}
                    onSeek={(ms) => void seek(ms)}
                  />
                )}
                {drawer === "search" && (
                  <QuickSearchPanel
                    key="search-panel"
                    onPlayTrack={(t) => {
                      void playTrack(t);
                      setDrawer("none");
                    }}
                  />
                )}
                {drawer === "queue" && (
                  <QueuePanel
                    key="queue-panel"
                    onPlayTrack={(t) => {
                      void playTrack(t);
                      setDrawer("none");
                    }}
                  />
                )}
                {drawer === "sync" && (
                  <SyncDrawer
                    key="sync-drawer"
                    syncProgress={syncProgress}
                    spotifyConnected={playerState.spotify_connected}
                    soundcloudConnected={playerState.soundcloud_connected}
                    onOpenAuth={() => setDrawer("auth")}
                  />
                )}
                {drawer === "auth" && (
                  <AuthPanel
                    key="auth-panel"
                    spotifyConnected={playerState.spotify_connected}
                    soundcloudConnected={playerState.soundcloud_connected}
                    onAuthUpdated={applyAuthStatus}
                  />
                )}
              </AnimatePresence>
            </motion.div>
          )}
        </AnimatePresence>
      </motion.div>
    </div>
  );
};
