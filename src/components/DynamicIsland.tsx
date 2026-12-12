import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { useIslandController } from "../hooks/useIslandController";
import { useLiveLyrics } from "../hooks/useLiveLyrics";
import { ipc, isTauriRuntime, type IslandAlignment } from "../types/ipc";
import { extractDominantColor } from "../utils/dominantColor";
import { BLUR, SCALE, SPRING, TRANSITION } from "../utils/motionTokens";
import { webAudioPlayer } from "../utils/webAudioPlayer";
import { AudioVisualizer } from "./AudioVisualizer";
import { AuthPanel, type IslandAppearance } from "./AuthPanel";
import {
  CollapseIcon,
  HeartIcon,
  LyricsIcon,
  MusicNoteIcon,
  NextIcon,
  PauseIcon,
  PinIcon,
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

const DRAWER_BUTTONS: Array<{
  id: Exclude<DrawerMode, "none">;
  label: string;
  Icon: React.FC<{ className?: string }>;
}> = [
  { id: "lyrics", label: "Synced Lyrics", Icon: LyricsIcon },
  { id: "search", label: "Quick Search", Icon: SearchIcon },
  { id: "queue", label: "Up Next Queue", Icon: QueueIcon },
  { id: "sync", label: "Cross-Platform Sync", Icon: SyncIcon },
  { id: "auth", label: "Connect Accounts", Icon: SettingsIcon },
];

const DEFAULT_APPEARANCE: IslandAppearance = {
  theme: "obsidian",
  opacity: 82,
  align: "center",
};

function loadAppearance(): IslandAppearance {
  try {
    const raw = localStorage.getItem("island_appearance");
    if (!raw) return DEFAULT_APPEARANCE;
    const parsed = JSON.parse(raw) as Partial<IslandAppearance>;
    const theme =
      parsed.theme === "obsidian" ||
      parsed.theme === "oled" ||
      parsed.theme === "frosted" ||
      parsed.theme === "ghost"
        ? parsed.theme
        : DEFAULT_APPEARANCE.theme;
    const opacity =
      typeof parsed.opacity === "number" && Number.isFinite(parsed.opacity)
        ? Math.min(100, Math.max(25, Math.round(parsed.opacity)))
        : DEFAULT_APPEARANCE.opacity;
    const align =
      parsed.align === "left" ||
      parsed.align === "center" ||
      parsed.align === "right"
        ? parsed.align
        : DEFAULT_APPEARANCE.align;
    return { theme, opacity, align };
  } catch {
    return DEFAULT_APPEARANCE;
  }
}

export const DynamicIsland: React.FC = () => {
  const {
    playerState,
    syncProgress,
    isHovered,
    isPeeking,
    isLoadingAudio,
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
  const [pinnedLyrics, setPinnedLyrics] = useState<boolean>(() => {
    try {
      return localStorage.getItem("island_pinned_lyrics") === "true";
    } catch {
      return false;
    }
  });
  const [appearance, setAppearance] = useState<IslandAppearance>(loadAppearance);
  const [wheelBadge, setWheelBadge] = useState<string | null>(null);
  const wheelTimerRef = useRef<number | null>(null);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const pillRef = useRef<HTMLDivElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const handleAppearanceChange = (next: IslandAppearance) => {
    setAppearance(next);
    try {
      localStorage.setItem("island_appearance", JSON.stringify(next));
    } catch {
      // ignore storage quota errors
    }
  };

  const handleAlignChange = (align: IslandAlignment, cycleMonitor: boolean) => {
    handleAppearanceChange({ ...appearance, align });
    if (isTauriRuntime()) {
      void ipc.setIslandAlignment(align, cycleMonitor).catch(() => {});
    }
  };

  useEffect(() => {
    if (!isTauriRuntime()) return;
    if (appearance.align !== "center") {
      void ipc.setIslandAlignment(appearance.align, false).catch(() => {});
    }
    // Only apply saved alignment once on initial mount
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const isExpanded =
    !forceCollapsed &&
    (isHovered || isPeeking || isLoadingAudio || drawer !== "none");
  const track = playerState.track;
  const isSpotify = playerState.active_source === "spotify";
  const activeCoverUrl =
    (track?.id ? customAvatars[track.id] : undefined) ?? track?.cover_url ?? null;

  // Always fetch & track live synced lyrics so they appear inline in the compact pill
  const {
    lyrics,
    loading: lyricsLoading,
    activeIndex,
    activeLine,
    nextLine,
    offsetMs,
    adjustOffset,
    searchManual,
    applyManualLyrics,
  } = useLiveLyrics(track, playerState.progress_ms);
  const showInlineLyric = Boolean(activeLine && playerState.is_playing);
  const showInlineMeta = Boolean(!showInlineLyric && playerState.is_playing && track);
  const showPinnedBar = Boolean(
    pinnedLyrics && playerState.is_playing && activeLine && drawer === "none"
  );

  const togglePinnedLyrics = () => {
    setPinnedLyrics((prev) => {
      const next = !prev;
      try {
        localStorage.setItem("island_pinned_lyrics", String(next));
      } catch {
        // ignore storage quota errors
      }
      return next;
    });
  };

  useEffect(() => {
    return () => {
      if (wheelTimerRef.current !== null) {
        window.clearTimeout(wheelTimerRef.current);
      }
    };
  }, []);

  // 60fps Beat-Reactive Lyric Glow via CSS custom property (zero React re-renders)
  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    if (!playerState.is_playing || !activeLine) {
      el.style.setProperty("--lyric-glow", "0.25");
      return;
    }

    let rafId = 0;
    const tick = (t: number) => {
      const energy = webAudioPlayer.getAudioEnergy();
      const level =
        energy > 0.01
          ? Math.min(1, 0.25 + energy * 0.95)
          : 0.35 + 0.22 * (0.5 + 0.5 * Math.sin(t * 0.0042));
      el.style.setProperty("--lyric-glow", level.toFixed(3));
      rafId = window.requestAnimationFrame(tick);
    };
    rafId = window.requestAnimationFrame(tick);

    return () => {
      window.cancelAnimationFrame(rafId);
      el.style.setProperty("--lyric-glow", "0.25");
    };
  }, [playerState.is_playing, Boolean(activeLine)]);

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
          // ignore storage quota errors
        }
        return next;
      });
    };
    reader.readAsDataURL(file);
    e.target.value = "";
  };

  // Lock window interactivity while any drawer (Search/Sync/Auth) is open so inputs & <select> never lose focus
  useEffect(() => {
    if (!isTauriRuntime()) return;
    void ipc.setDrawerLock(drawer !== "none").catch(() => {});
  }, [drawer]);

  const collapseNow = () => {
    setDrawer("none");
    setShowVolume(false);
    setIsHovered(false);
    setForceCollapsed(true);
  };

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

  useEffect(() => {
    let active = true;
    void extractDominantColor(activeCoverUrl, playerState.active_source).then(
      (rgb) => {
        if (active) setAccentRgb(rgb);
      }
    );
    return () => {
      active = false;
    };
  }, [activeCoverUrl, playerState.active_source]);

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

  const targetWidth = isExpanded
    ? 440
    : showInlineLyric
      ? 512
      : showInlineMeta
        ? 396
        : 272;
  const targetHeight = !isExpanded ? 38 : drawer === "none" ? 196 : 408;
  const targetRadius = isExpanded ? 28 : 999;

  const duration = track?.duration_ms ?? 0;
  const remainingMs = Math.max(0, duration - playerState.progress_ms);
  const progressPct =
    duration > 0 ? Math.min(100, (playerState.progress_ms / duration) * 100) : 0;

  const flashWheelBadge = (label: string) => {
    setWheelBadge(label);
    if (wheelTimerRef.current !== null) {
      window.clearTimeout(wheelTimerRef.current);
    }
    wheelTimerRef.current = window.setTimeout(() => {
      setWheelBadge(null);
      wheelTimerRef.current = null;
    }, 1000);
  };

  const handleWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    if (drawer !== "none" || e.deltaY === 0) return;
    const step = e.deltaY < 0 ? 1 : -1;
    if (e.shiftKey) {
      if (!duration) return;
      const nextMs = Math.max(
        0,
        Math.min(duration, playerState.progress_ms + step * 5000)
      );
      void seek(nextMs);
      flashWheelBadge(step > 0 ? "+5s" : "-5s");
    } else {
      const nextVol = Math.max(
        0,
        Math.min(100, Math.round(playerState.volume_percent + step * 5))
      );
      void setVolume(nextVol);
      flashWheelBadge(`${nextVol}%`);
    }
  };

  const handleSeekClick = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!duration) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const ratio = Math.min(
      1,
      Math.max(0, (e.clientX - rect.left) / rect.width)
    );
    void seek(ratio * duration);
  };

  const titleText =
    track?.title ?? (isSpotify ? "Spotify Ready" : "SoundCloud Ready");
  const artistText = isLoadingAudio
    ? "Đang tải luồng âm thanh..."
    : (track?.artist ??
      (isSpotify
        ? "Mở Spotify hoặc tìm bài ở 🔍"
        : "Bấm 🔍 để tìm & phát nhạc ngay"));
  const needsMarquee = titleText.length > 18;

  const isFrosted = appearance.theme === "frosted";
  const alpha = Math.min(1, Math.max(0.25, appearance.opacity / 100));
  const pillBgColor =
    appearance.theme === "oled"
      ? `rgba(0, 0, 0, ${alpha})`
      : appearance.theme === "frosted"
        ? `rgba(244, 245, 248, ${alpha})`
        : appearance.theme === "ghost"
          ? `rgba(12, 12, 16, ${(alpha * 0.55).toFixed(3)})`
          : `rgba(9, 9, 12, ${alpha})`;
  const pillBlurClass =
    appearance.theme === "ghost"
      ? "backdrop-blur-md"
      : appearance.theme === "oled"
        ? "backdrop-blur-xl"
        : "backdrop-blur-2xl";
  const primaryTextCls = isFrosted ? "text-zinc-900" : "text-white";
  const secondaryTextCls = isFrosted ? "text-zinc-600" : "text-zinc-400";
  const subtleDividerCls = isFrosted ? "bg-black/15" : "bg-white/15";
  const beatGlowTextShadow = `0 0 calc(8px + 14px * var(--lyric-glow, 0.4)) rgba(${accentRgb}, calc(0.45 + 0.5 * var(--lyric-glow, 0.4))), 0 0 calc(2px + 6px * var(--lyric-glow, 0.4)) rgba(255, 255, 255, calc(0.12 + 0.32 * var(--lyric-glow, 0.4)))`;

  return (
    <div
      ref={containerRef}
      className="w-full h-full flex flex-col items-center justify-start pt-3 pointer-events-none"
    >
      <motion.div
        ref={pillRef}
        onWheel={handleWheel}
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
        transition={SPRING.morph}
        style={{
          backgroundColor: pillBgColor,
          boxShadow: isExpanded
            ? isFrosted
              ? `0 22px 48px -12px rgba(0,0,0,0.35), 0 0 28px -6px rgba(${accentRgb}, 0.35), inset 0 1px 0 rgba(255,255,255,0.65), inset 0 0 0 1px rgba(0,0,0,0.12)`
              : `0 22px 48px -12px rgba(0,0,0,0.9), 0 0 32px -6px rgba(${accentRgb}, 0.44), inset 0 1px 0 rgba(255,255,255,0.16), inset 0 0 0 1px rgba(${accentRgb}, 0.28)`
            : isFrosted
              ? `0 10px 26px -6px rgba(0,0,0,0.28), 0 0 16px -4px rgba(${accentRgb}, 0.3), inset 0 1px 0 rgba(255,255,255,0.65), inset 0 0 0 1px rgba(0,0,0,0.10)`
              : `0 10px 26px -6px rgba(0,0,0,0.85), 0 0 18px -4px rgba(${accentRgb}, 0.36), inset 0 1px 0 rgba(255,255,255,0.14), inset 0 0 0 1px rgba(255,255,255,0.08)`,
        }}
        className={`pointer-events-auto relative overflow-hidden ${pillBlurClass} ${primaryTextCls} transition-colors duration-200`}
      >
        {/* Obsidian glass specular top rim & dominant color radial wash */}
        <div
          className="pointer-events-none absolute inset-0 opacity-25 transition-colors duration-700"
          style={{
            background: `radial-gradient(ellipse at 18% 0%, rgba(${accentRgb}, 0.7), transparent 62%), linear-gradient(180deg, rgba(255,255,255,0.08) 0%, transparent 28%)`,
          }}
        />

        {/* Floating Volume / Seek Wheel Badge */}
        <AnimatePresence>
          {wheelBadge && (
            <motion.div
              key="wheel-badge"
              initial={{ opacity: 0, scale: 0.85, filter: BLUR.icon }}
              animate={{ opacity: 1, scale: 1, filter: BLUR.none }}
              exit={{
                opacity: 0,
                scale: 0.85,
                filter: BLUR.icon,
                transition: TRANSITION.swap,
              }}
              transition={TRANSITION.swap}
              className="pointer-events-none absolute top-1.5 right-3 z-30 px-2 py-0.5 rounded-full bg-black/85 border border-white/15 text-[10px] font-mono font-semibold tabular-nums text-white shadow-lg"
            >
              {wheelBadge}
            </motion.div>
          )}
        </AnimatePresence>

        <AnimatePresence mode="wait" initial={false}>
          {!isExpanded ? (
            /* ==================== COMPACT (IDLE) STATE ==================== */
            <motion.div
              key="compact"
              initial={{ opacity: 0, filter: BLUR.icon }}
              animate={{ opacity: 1, filter: BLUR.none }}
              exit={{
                opacity: 0,
                filter: BLUR.icon,
                transition: TRANSITION.panelOut,
              }}
              transition={TRANSITION.fade}
              className="relative z-10 h-full w-full px-2.5 flex items-center justify-between gap-2"
            >
              {/* Left: Rotating mini music avatar + Track Title (always visible) */}
              <div className="flex items-center gap-2 shrink-0 max-w-[156px]">
                <div
                  className={`w-6 h-6 rounded-full overflow-hidden shrink-0 bg-zinc-800 ring-1 ring-white/20 flex items-center justify-center ${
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

                <div className="min-w-0 overflow-hidden">
                  {!showInlineLyric && needsMarquee ? (
                    <div
                      className={`flex whitespace-nowrap animate-marquee text-[11px] font-semibold tracking-[-0.01em] ${
                        isFrosted ? "text-zinc-900" : "text-zinc-100"
                      }`}
                    >
                      <span className="pr-6">{titleText}</span>
                      <span className="pr-6">{titleText}</span>
                    </div>
                  ) : (
                    <p
                      className={`truncate text-[11px] font-semibold tracking-[-0.01em] ${
                        isFrosted ? "text-zinc-900" : "text-zinc-100"
                      }`}
                    >
                      {titleText}
                    </p>
                  )}
                </div>
              </div>

              {/* Center: Live Inline Synced Lyric Ribbon OR Artist • -mm:ss */}
              {showInlineLyric && activeLine ? (
                <>
                  <span className={`w-px h-3.5 ${subtleDividerCls} shrink-0`} />
                  <div className="flex-1 min-w-0 overflow-hidden px-1">
                    <AnimatePresence mode="wait" initial={false}>
                      <motion.div
                        key={`${activeLine.time_ms}-${activeLine.text}`}
                        initial={{ opacity: 0, y: 5, filter: BLUR.icon }}
                        animate={{ opacity: 1, y: 0, filter: BLUR.none }}
                        exit={{
                          opacity: 0,
                          y: -5,
                          filter: BLUR.icon,
                          transition: TRANSITION.swap,
                        }}
                        transition={TRANSITION.swap}
                        className="w-full overflow-hidden"
                        title={activeLine.text}
                      >
                        {activeLine.text.length > 34 ? (
                          <div className="flex whitespace-nowrap animate-marquee text-[11px] font-medium tracking-[-0.005em]">
                            <span
                              className="pr-8"
                              style={{
                                color: isFrosted
                                  ? `rgb(${accentRgb})`
                                  : `rgba(${accentRgb}, 0.98)`,
                                textShadow: beatGlowTextShadow,
                              }}
                            >
                              {activeLine.text}
                            </span>
                            <span
                              className="pr-8"
                              style={{
                                color: isFrosted
                                  ? `rgb(${accentRgb})`
                                  : `rgba(${accentRgb}, 0.98)`,
                                textShadow: beatGlowTextShadow,
                              }}
                            >
                              {activeLine.text}
                            </span>
                          </div>
                        ) : (
                          <p
                            className="truncate text-[11px] font-medium tracking-[-0.005em]"
                            style={{
                              color: isFrosted
                                ? `rgb(${accentRgb})`
                                : `rgba(${accentRgb}, 0.98)`,
                              textShadow: beatGlowTextShadow,
                            }}
                          >
                            {activeLine.text}
                          </p>
                        )}
                      </motion.div>
                    </AnimatePresence>
                  </div>
                </>
              ) : showInlineMeta && track ? (
                <>
                  <span className={`w-px h-3.5 ${subtleDividerCls} shrink-0`} />
                  <div
                    className={`flex-1 min-w-0 flex items-center gap-1.5 px-1 text-[10.5px] ${secondaryTextCls}`}
                  >
                    <span className="truncate">{track.artist}</span>
                    {duration > 0 && (
                      <>
                        <span className="opacity-50 shrink-0">•</span>
                        <span
                          className={`font-mono tabular-nums shrink-0 ${
                            isFrosted ? "text-zinc-800" : "text-zinc-300"
                          }`}
                        >
                          -{formatTime(remainingMs)}
                        </span>
                      </>
                    )}
                  </div>
                </>
              ) : null}

              {/* Right: Live clock + Reactive mini visualizer */}
              <div className="flex items-center gap-2 shrink-0">
                <span
                  className={`text-[10px] font-mono tabular-nums pl-1.5 border-l ${
                    isFrosted
                      ? "text-zinc-700 border-black/15"
                      : "text-zinc-300 border-white/10"
                  }`}
                >
                  {formatClock(now)}
                </span>
                <AudioVisualizer
                  isPlaying={playerState.is_playing}
                  accentRgb={accentRgb}
                />
              </div>
            </motion.div>
          ) : (
            /* ==================== EXPANDED & DRAWER STATE ==================== */
            <motion.div
              key="expanded"
              initial={{ opacity: 0, filter: BLUR.icon }}
              animate={{ opacity: 1, filter: BLUR.none }}
              exit={{
                opacity: 0,
                filter: BLUR.icon,
                transition: TRANSITION.panelOut,
              }}
              transition={TRANSITION.fade}
              className="relative z-10 h-full w-full p-3.5 flex flex-col justify-between"
            >
              {/* Top Status Bar: Live Clock & Date + Source Switcher Badge */}
              <div
                className={`flex items-center justify-between mb-2 text-[10px] ${secondaryTextCls}`}
              >
                <div className="flex items-center gap-1.5 font-mono tabular-nums">
                  <span
                    className={`font-semibold tracking-tight ${
                      isFrosted ? "text-zinc-900" : "text-zinc-100"
                    }`}
                  >
                    {formatClock(now, true)}
                  </span>
                  <span className="opacity-50">•</span>
                  <span className={secondaryTextCls}>{formatDateLabel(now)}</span>
                </div>

                <motion.button
                  whileTap={{ scale: SCALE.press }}
                  transition={SPRING.press}
                  onClick={() =>
                    void switchSource(isSpotify ? "soundcloud" : "spotify")
                  }
                  aria-label={`Switch source to ${isSpotify ? "SoundCloud" : "Spotify"}`}
                  title={`Switch to ${isSpotify ? "SoundCloud" : "Spotify"}`}
                  className={`shrink-0 flex items-center gap-1 px-2.5 py-0.5 rounded-full text-[10px] font-semibold transition-colors duration-200 border ${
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
                </motion.button>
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
                <motion.button
                  type="button"
                  whileTap={{ scale: SCALE.press }}
                  transition={SPRING.press}
                  onClick={() => fileInputRef.current?.click()}
                  aria-label="Customize track avatar"
                  title="Click to customize track avatar"
                  className="group relative w-14 h-14 rounded-2xl overflow-hidden shrink-0 bg-zinc-900 ring-1 ring-white/15 flex items-center justify-center shadow-lg"
                  style={{
                    boxShadow: `0 8px 24px -6px rgba(${accentRgb}, 0.45)`,
                  }}
                >
                  {activeCoverUrl ? (
                    <img
                      src={activeCoverUrl}
                      alt={titleText}
                      className="w-full h-full object-cover transition-transform duration-300 group-hover:scale-105"
                    />
                  ) : (
                    <MusicNoteIcon className="w-6 h-6 text-zinc-500" />
                  )}
                  <span className="absolute inset-0 bg-black/60 opacity-0 group-hover:opacity-100 transition-opacity duration-200 flex items-center justify-center text-[9px] font-semibold tracking-wide text-white">
                    Đổi ảnh
                  </span>
                </motion.button>

                <div className="flex-1 min-w-0">
                  <p
                    className={`truncate text-[14px] font-semibold tracking-[-0.015em] leading-snug ${primaryTextCls}`}
                  >
                    {titleText}
                  </p>
                  <p className={`truncate text-xs mt-0.5 ${secondaryTextCls}`}>
                    {artistText}
                  </p>

                  {activeLine ? (
                    <div className="mt-1 overflow-hidden h-4">
                      <AnimatePresence mode="wait" initial={false}>
                        <motion.p
                          key={`exp-${activeLine.time_ms}-${activeLine.text}`}
                          initial={{ opacity: 0, y: 4, filter: BLUR.icon }}
                          animate={{ opacity: 1, y: 0, filter: BLUR.none }}
                          exit={{
                            opacity: 0,
                            y: -4,
                            filter: BLUR.icon,
                            transition: TRANSITION.swap,
                          }}
                          transition={TRANSITION.swap}
                          className="truncate text-[11px] font-medium"
                          style={{ color: `rgba(${accentRgb}, 0.95)` }}
                        >
                          ♪ {activeLine.text}
                        </motion.p>
                      </AnimatePresence>
                    </div>
                  ) : null}

                  {playerState.error && (
                    <p
                      className="truncate text-[10px] text-rose-400 mt-0.5"
                      title={playerState.error}
                    >
                      {playerState.error}
                    </p>
                  )}
                </div>
              </div>

              {/* Progress / Interactive Seek Bar with spring.progress */}
              <div className="mt-2.5 space-y-1">
                <div
                  onClick={handleSeekClick}
                  role="slider"
                  aria-label="Track progress"
                  aria-valuemin={0}
                  aria-valuemax={duration}
                  aria-valuenow={playerState.progress_ms}
                  className="group relative h-2 w-full flex items-center cursor-pointer"
                >
                  <div className="h-1 group-hover:h-1.5 transition-[height] duration-150 w-full rounded-full bg-white/10 overflow-hidden">
                    <motion.div
                      className="h-full rounded-full"
                      animate={{ width: `${progressPct}%` }}
                      transition={SPRING.progress}
                      style={{
                        backgroundColor: `rgb(${accentRgb})`,
                      }}
                    />
                  </div>
                  <motion.div
                    className="w-2.5 h-2.5 rounded-full bg-white shadow-md opacity-0 group-hover:opacity-100 transition-opacity duration-150 absolute -ml-1.5 pointer-events-none"
                    animate={{ left: `${progressPct}%` }}
                    transition={SPRING.progress}
                  />
                </div>
                <div className="flex items-center justify-between text-[10px] font-mono tabular-nums text-zinc-500">
                  <span>{formatTime(playerState.progress_ms)}</span>
                  <span>{formatTime(duration)}</span>
                </div>
              </div>

              {/* Bottom Controls Row */}
              <div className="mt-1 flex items-center justify-between">
                {/* Left: Like, Smart Fallback & Volume */}
                <div className="relative flex items-center gap-0.5">
                  <motion.button
                    whileTap={{ scale: SCALE.press }}
                    transition={SPRING.press}
                    onClick={() => void toggleLike()}
                    aria-label={
                      playerState.is_liked ? "Remove Like" : "Like Track"
                    }
                    title={playerState.is_liked ? "Remove Like" : "Like Track"}
                    className={`p-1.5 rounded-full transition-colors duration-150 ${
                      playerState.is_liked
                        ? "text-rose-500 hover:bg-rose-500/15"
                        : "text-zinc-400 hover:text-white hover:bg-white/10"
                    }`}
                  >
                    <motion.span
                      key={playerState.is_liked ? "liked" : "unliked"}
                      initial={{ scale: 0.75 }}
                      animate={{ scale: 1 }}
                      transition={SPRING.checkPop}
                      className="block"
                    >
                      <HeartIcon
                        className="w-3.5 h-3.5"
                        filled={playerState.is_liked}
                      />
                    </motion.span>
                  </motion.button>

                  <motion.button
                    whileTap={{ scale: SCALE.press }}
                    transition={SPRING.press}
                    onClick={() => void smartFallbackSwitch()}
                    aria-label="Smart Fallback: Play on other platform"
                    title="Smart Fallback: Play on other platform"
                    className="p-1.5 rounded-full text-zinc-400 hover:text-amber-300 hover:bg-white/10 transition-colors duration-150"
                  >
                    <SparklesIcon className="w-3.5 h-3.5" />
                  </motion.button>

                  <motion.button
                    whileTap={{ scale: SCALE.press }}
                    transition={SPRING.press}
                    onClick={togglePinnedLyrics}
                    aria-label={
                      pinnedLyrics
                        ? "Unpin Floating Mini-Lyrics"
                        : "Pin Floating Mini-Lyrics"
                    }
                    title={
                      pinnedLyrics
                        ? "Unpin Floating Mini-Lyrics"
                        : "Pin Floating Mini-Lyrics"
                    }
                    className={`p-1.5 rounded-full transition-colors duration-150 ${
                      pinnedLyrics
                        ? "bg-white/15"
                        : "text-zinc-400 hover:text-white hover:bg-white/10"
                    }`}
                    style={
                      pinnedLyrics
                        ? { color: `rgb(${accentRgb})` }
                        : undefined
                    }
                  >
                    <motion.span
                      key={pinnedLyrics ? "pinned" : "unpinned"}
                      initial={{ scale: 0.75 }}
                      animate={{ scale: 1 }}
                      transition={SPRING.checkPop}
                      className="block"
                    >
                      <PinIcon className="w-3.5 h-3.5" filled={pinnedLyrics} />
                    </motion.span>
                  </motion.button>

                  <motion.button
                    whileTap={{ scale: SCALE.press }}
                    transition={SPRING.press}
                    onClick={() => setShowVolume((v) => !v)}
                    aria-label="Volume"
                    title="Volume"
                    className={`p-1.5 rounded-full transition-colors duration-150 ${
                      showVolume
                        ? "text-white bg-white/15"
                        : "text-zinc-400 hover:text-white hover:bg-white/10"
                    }`}
                  >
                    <VolumeIcon className="w-3.5 h-3.5" />
                  </motion.button>

                  <AnimatePresence>
                    {showVolume && (
                      <motion.input
                        initial={{ opacity: 0, width: 0 }}
                        animate={{ opacity: 1, width: 56 }}
                        exit={{
                          opacity: 0,
                          width: 0,
                          transition: TRANSITION.panelOut,
                        }}
                        transition={TRANSITION.fade}
                        type="range"
                        min={0}
                        max={100}
                        aria-label="Volume level"
                        value={playerState.volume_percent}
                        onChange={(e) => void setVolume(Number(e.target.value))}
                        className="h-1 accent-white cursor-pointer ml-1"
                      />
                    )}
                  </AnimatePresence>
                </div>

                {/* Center: Prev / Play-Pause / Next (no hover scale, crisp spring.press) */}
                <div className="flex items-center gap-1.5">
                  <motion.button
                    whileTap={{ scale: SCALE.press }}
                    transition={SPRING.press}
                    onClick={() => void prevTrack()}
                    aria-label="Previous track"
                    title="Previous"
                    className="p-1.5 rounded-full text-zinc-300 hover:text-white hover:bg-white/10 transition-colors duration-150"
                  >
                    <PrevIcon className="w-4 h-4" />
                  </motion.button>

                  <motion.button
                    whileTap={{ scale: SCALE.press }}
                    transition={SPRING.press}
                    disabled={isLoadingAudio}
                    onClick={() => {
                      if (isLoadingAudio) return;
                      if (!track && !isSpotify) {
                        setDrawer("search");
                        return;
                      }
                      void togglePlay();
                    }}
                    aria-label={
                      isLoadingAudio
                        ? "Loading audio"
                        : playerState.is_playing
                          ? "Pause"
                          : "Play"
                    }
                    title={
                      isLoadingAudio
                        ? "Loading audio..."
                        : playerState.is_playing
                          ? "Pause"
                          : "Play"
                    }
                    className="w-8 h-8 rounded-full bg-white text-black hover:bg-zinc-200 disabled:opacity-80 flex items-center justify-center transition-colors duration-150 shadow-md"
                  >
                    <AnimatePresence mode="wait" initial={false}>
                      {isLoadingAudio ? (
                        <motion.span
                          key="loading"
                          initial={{ opacity: 0, scale: SCALE.icon }}
                          animate={{ opacity: 1, scale: 1 }}
                          exit={{
                            opacity: 0,
                            scale: SCALE.icon,
                            transition: TRANSITION.swap,
                          }}
                          transition={TRANSITION.swap}
                          className="w-4 h-4 rounded-full border-2 border-black/25 border-t-black animate-spin"
                        />
                      ) : playerState.is_playing ? (
                        <motion.span
                          key="pause"
                          initial={{
                            opacity: 0,
                            scale: SCALE.icon,
                            filter: BLUR.icon,
                          }}
                          animate={{ opacity: 1, scale: 1, filter: BLUR.none }}
                          exit={{
                            opacity: 0,
                            scale: SCALE.icon,
                            filter: BLUR.icon,
                            transition: TRANSITION.swap,
                          }}
                          transition={TRANSITION.swap}
                          className="flex items-center justify-center"
                        >
                          <PauseIcon className="w-4 h-4" />
                        </motion.span>
                      ) : (
                        <motion.span
                          key="play"
                          initial={{
                            opacity: 0,
                            scale: SCALE.icon,
                            filter: BLUR.icon,
                          }}
                          animate={{ opacity: 1, scale: 1, filter: BLUR.none }}
                          exit={{
                            opacity: 0,
                            scale: SCALE.icon,
                            filter: BLUR.icon,
                            transition: TRANSITION.swap,
                          }}
                          transition={TRANSITION.swap}
                          className="flex items-center justify-center"
                        >
                          <PlayIcon className="w-4 h-4 ml-0.5" />
                        </motion.span>
                      )}
                    </AnimatePresence>
                  </motion.button>

                  <motion.button
                    whileTap={{ scale: SCALE.press }}
                    transition={SPRING.press}
                    onClick={() => void nextTrack()}
                    aria-label="Next track"
                    title="Next"
                    className="p-1.5 rounded-full text-zinc-300 hover:text-white hover:bg-white/10 transition-colors duration-150"
                  >
                    <NextIcon className="w-4 h-4" />
                  </motion.button>
                </div>

                {/* Right: Gliding Active Drawer Indicator + Collapse */}
                <div className="flex items-center gap-0.5">
                  {DRAWER_BUTTONS.map(({ id, label, Icon }) => {
                    const active = drawer === id;
                    return (
                      <motion.button
                        key={id}
                        whileTap={{ scale: SCALE.press }}
                        transition={SPRING.press}
                        onClick={() =>
                          setDrawer((d) => (d === id ? "none" : id))
                        }
                        aria-label={label}
                        title={label}
                        className={`relative p-1.5 rounded-full transition-colors duration-150 ${
                          active
                            ? "text-black"
                            : "text-zinc-400 hover:text-white hover:bg-white/10"
                        }`}
                      >
                        {active && (
                          <motion.span
                            layoutId="drawer-active-pill"
                            transition={SPRING.selection}
                            className="absolute inset-0 rounded-full bg-white shadow-sm"
                          />
                        )}
                        <Icon className="relative z-10 w-3.5 h-3.5" />
                      </motion.button>
                    );
                  })}

                  <motion.button
                    whileTap={{ scale: SCALE.press }}
                    transition={SPRING.press}
                    onClick={collapseNow}
                    aria-label="Collapse to pill"
                    title="Collapse to Pill (Esc)"
                    className="p-1.5 rounded-full text-zinc-400 hover:text-white hover:bg-white/10 transition-colors duration-150"
                  >
                    <CollapseIcon className="w-3.5 h-3.5" />
                  </motion.button>
                </div>
              </div>

              {/* Expandable Drawer Panels with Animate UI blur.panel handoff */}
              <AnimatePresence mode="wait">
                {drawer === "lyrics" && (
                  <motion.div
                    key="lyrics-wrap"
                    initial={{ opacity: 0, filter: BLUR.panel, y: 4 }}
                    animate={{ opacity: 1, filter: BLUR.none, y: 0 }}
                    exit={{
                      opacity: 0,
                      filter: BLUR.panel,
                      y: -4,
                      transition: TRANSITION.panelOut,
                    }}
                    transition={TRANSITION.panelIn}
                  >
                    <LyricsPanel
                      lyrics={lyrics}
                      loading={lyricsLoading}
                      activeIndex={activeIndex}
                      accentRgb={accentRgb}
                      offsetMs={offsetMs}
                      trackTitle={track?.title}
                      trackArtist={track?.artist}
                      onSeek={(ms) => void seek(ms)}
                      onAdjustOffset={adjustOffset}
                      onSearchManual={searchManual}
                      onApplyManualLyrics={applyManualLyrics}
                    />
                  </motion.div>
                )}
                {drawer === "search" && (
                  <motion.div
                    key="search-wrap"
                    initial={{ opacity: 0, filter: BLUR.panel, y: 4 }}
                    animate={{ opacity: 1, filter: BLUR.none, y: 0 }}
                    exit={{
                      opacity: 0,
                      filter: BLUR.panel,
                      y: -4,
                      transition: TRANSITION.panelOut,
                    }}
                    transition={TRANSITION.panelIn}
                  >
                    <QuickSearchPanel
                      onPlayTrack={(t) => {
                        setForceCollapsed(false);
                        setDrawer("none");
                        void playTrack(t);
                      }}
                    />
                  </motion.div>
                )}
                {drawer === "queue" && (
                  <motion.div
                    key="queue-wrap"
                    initial={{ opacity: 0, filter: BLUR.panel, y: 4 }}
                    animate={{ opacity: 1, filter: BLUR.none, y: 0 }}
                    exit={{
                      opacity: 0,
                      filter: BLUR.panel,
                      y: -4,
                      transition: TRANSITION.panelOut,
                    }}
                    transition={TRANSITION.panelIn}
                  >
                    <QueuePanel
                      onPlayTrack={(t) => {
                        setForceCollapsed(false);
                        setDrawer("none");
                        void playTrack(t);
                      }}
                    />
                  </motion.div>
                )}
                {drawer === "sync" && (
                  <motion.div
                    key="sync-wrap"
                    initial={{ opacity: 0, filter: BLUR.panel, y: 4 }}
                    animate={{ opacity: 1, filter: BLUR.none, y: 0 }}
                    exit={{
                      opacity: 0,
                      filter: BLUR.panel,
                      y: -4,
                      transition: TRANSITION.panelOut,
                    }}
                    transition={TRANSITION.panelIn}
                  >
                    <SyncDrawer
                      syncProgress={syncProgress}
                      spotifyConnected={playerState.spotify_connected}
                      soundcloudConnected={playerState.soundcloud_connected}
                      onOpenAuth={() => setDrawer("auth")}
                      onPlayTrack={(t) => {
                        setForceCollapsed(false);
                        setDrawer("none");
                        void playTrack(t);
                      }}
                    />
                  </motion.div>
                )}
                {drawer === "auth" && (
                  <motion.div
                    key="auth-wrap"
                    initial={{ opacity: 0, filter: BLUR.panel, y: 4 }}
                    animate={{ opacity: 1, filter: BLUR.none, y: 0 }}
                    exit={{
                      opacity: 0,
                      filter: BLUR.panel,
                      y: -4,
                      transition: TRANSITION.panelOut,
                    }}
                    transition={TRANSITION.panelIn}
                  >
                    <AuthPanel
                      spotifyConnected={playerState.spotify_connected}
                      soundcloudConnected={playerState.soundcloud_connected}
                      onAuthUpdated={applyAuthStatus}
                      appearance={appearance}
                      onAppearanceChange={handleAppearanceChange}
                      onAlignChange={handleAlignChange}
                    />
                  </motion.div>
                )}
              </AnimatePresence>
            </motion.div>
          )}
        </AnimatePresence>
      </motion.div>

      {/* Pinned Click-Through Floating Mini-Lyrics Bar (outside pillRef so always click-through) */}
      <AnimatePresence>
        {showPinnedBar && activeLine && (
          <motion.div
            key="pinned-mini-lyrics"
            initial={{ opacity: 0, y: -6, scale: 0.96, filter: BLUR.panel }}
            animate={{ opacity: 1, y: 0, scale: 1, filter: BLUR.none }}
            exit={{
              opacity: 0,
              y: -6,
              scale: 0.96,
              filter: BLUR.panel,
              transition: TRANSITION.panelOut,
            }}
            transition={TRANSITION.panelIn}
            style={{
              backgroundColor: pillBgColor,
              boxShadow: isFrosted
                ? `0 12px 30px -8px rgba(0,0,0,0.28), 0 0 22px -6px rgba(${accentRgb}, 0.28), inset 0 1px 0 rgba(255,255,255,0.65), inset 0 0 0 1px rgba(0,0,0,0.10)`
                : `0 12px 30px -8px rgba(0,0,0,0.85), 0 0 22px -6px rgba(${accentRgb}, 0.32), inset 0 1px 0 rgba(255,255,255,0.12), inset 0 0 0 1px rgba(255,255,255,0.08)`,
            }}
            className={`pointer-events-none mt-2 w-[420px] max-w-[92vw] px-4 py-2 rounded-2xl ${pillBlurClass} text-center overflow-hidden`}
          >
            <AnimatePresence mode="wait" initial={false}>
              <motion.div
                key={`pin-${activeLine.time_ms}-${activeLine.text}`}
                initial={{ opacity: 0, y: 6, filter: BLUR.icon }}
                animate={{ opacity: 1, y: 0, filter: BLUR.none }}
                exit={{
                  opacity: 0,
                  y: -6,
                  filter: BLUR.icon,
                  transition: TRANSITION.swap,
                }}
                transition={TRANSITION.swap}
                className="space-y-0.5"
              >
                <p
                  className={`truncate text-[12px] font-bold tracking-[-0.01em] leading-snug ${primaryTextCls}`}
                  style={{
                    textShadow: beatGlowTextShadow,
                  }}
                >
                  {activeLine.text}
                </p>
                {nextLine && (
                  <p
                    className={`truncate text-[10.5px] font-medium leading-tight ${
                      isFrosted ? "text-zinc-600/85" : "text-zinc-400/75"
                    }`}
                  >
                    {nextLine.text}
                  </p>
                )}
              </motion.div>
            </AnimatePresence>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
};
