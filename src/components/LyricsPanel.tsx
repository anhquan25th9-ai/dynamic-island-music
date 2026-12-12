import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import type { LyricSearchCandidate, SyncedLyrics } from "../types/ipc";
import { BLUR, SCALE, SPRING, TRANSITION } from "../utils/motionTokens";
import { SearchIcon } from "./Icons";

interface LyricsPanelProps {
  lyrics: SyncedLyrics | null;
  loading: boolean;
  transcribing?: boolean;
  activeIndex: number;
  accentRgb: string;
  offsetMs: number;
  trackTitle?: string;
  trackArtist?: string;
  onSeek: (ms: number) => void;
  onAdjustOffset: (deltaMs: number) => void;
  onSyncToLine?: (lineTimeMs: number) => void;
  onSearchManual: (query: string) => Promise<LyricSearchCandidate[]>;
  onApplyManualLyrics: (candidate: LyricSearchCandidate) => Promise<void>;
  onTranscribeWhisper?: () => Promise<void>;
}

function formatOffsetLabel(offsetMs: number): string {
  const sec = offsetMs / 1000;
  const formatted = sec.toFixed(1);
  return sec > 0 ? `+${formatted}s` : `${formatted}s`;
}

function formatDuration(ms: number): string {
  if (!ms || ms <= 0) return "--:--";
  const totalSec = Math.floor(ms / 1000);
  const m = Math.floor(totalSec / 60);
  const s = totalSec % 60;
  return `${m}:${s.toString().padStart(2, "0")}`;
}

function formatSourceBadge(lyrics: SyncedLyrics | null): string {
  if (!lyrics) return "Lyrics";
  const raw = (lyrics.source_name ?? "").trim();
  if (!raw) return lyrics.synced ? "LRCLIB" : "Plain";
  const lower = raw.toLowerCase();
  if (lower.includes("whisper")) return "Whisper AI";
  if (lower.includes("custom")) return "Custom";
  if (lower.includes("netease")) return "NetEase";
  if (lower.includes("auto")) return "Auto-Timed";
  if (lower.includes("lrclib")) return "LRCLIB";
  return raw;
}

export const LyricsPanel: React.FC<LyricsPanelProps> = ({
  lyrics,
  loading,
  transcribing = false,
  activeIndex,
  accentRgb,
  offsetMs,
  trackTitle,
  trackArtist,
  onSeek,
  onAdjustOffset,
  onSyncToLine,
  onSearchManual,
  onApplyManualLyrics,
  onTranscribeWhisper,
}) => {
  const activeRef = useRef<HTMLButtonElement | null>(null);
  const [showManualSearch, setShowManualSearch] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [applyingIdx, setApplyingIdx] = useState<number | null>(null);
  const [candidates, setCandidates] = useState<LyricSearchCandidate[]>([]);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [whisperError, setWhisperError] = useState<string | null>(null);
  const [hasSearched, setHasSearched] = useState(false);

  useEffect(() => {
    if (!showManualSearch) {
      activeRef.current?.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  }, [activeIndex, showManualSearch]);

  // Reset manual search state when track changes
  useEffect(() => {
    setShowManualSearch(false);
    setCandidates([]);
    setSearchError(null);
    setWhisperError(null);
    setHasSearched(false);
    setSearchQuery([trackTitle, trackArtist].filter(Boolean).join(" ").trim());
  }, [trackTitle, trackArtist]);

  const handleWhisperClick = async () => {
    if (!onTranscribeWhisper || transcribing) return;
    setWhisperError(null);
    setShowManualSearch(false);
    try {
      await onTranscribeWhisper();
    } catch (err) {
      setWhisperError(
        err instanceof Error ? err.message : String(err)
      );
    }
  };

  const handleToggleSearch = () => {
    setShowManualSearch((prev) => {
      const next = !prev;
      if (next && !searchQuery.trim()) {
        setSearchQuery(
          [trackTitle, trackArtist].filter(Boolean).join(" ").trim()
        );
      }
      return next;
    });
  };

  const handleManualSearchSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const q = searchQuery.trim();
    if (!q || searching) return;
    setSearching(true);
    setSearchError(null);
    setHasSearched(true);
    try {
      const results = await onSearchManual(q);
      setCandidates(results);
    } catch (err) {
      setSearchError(
        err instanceof Error ? err.message : "Failed to search lyrics"
      );
      setCandidates([]);
    } finally {
      setSearching(false);
    }
  };

  const handlePickCandidate = async (
    candidate: LyricSearchCandidate,
    idx: number
  ) => {
    if (applyingIdx !== null) return;
    setApplyingIdx(idx);
    try {
      await onApplyManualLyrics(candidate);
      setShowManualSearch(false);
    } finally {
      setApplyingIdx(null);
    }
  };

  const sourceBadge = formatSourceBadge(lyrics);

  return (
    <div className="mt-2.5 pt-2 border-t border-white/10 h-[196px] flex flex-col">
      {/* Top Bar: Source Badge + Offset Controls + Manual Search Toggle */}
      <div className="flex items-center justify-between gap-1.5 pb-2 shrink-0 text-[10px]">
        <div className="flex items-center gap-1.5 min-w-0">
          <span
            className="px-1.5 py-0.5 rounded-md font-semibold tracking-wide border text-[9.5px] shrink-0"
            style={{
              backgroundColor: `rgba(${accentRgb}, 0.14)`,
              borderColor: `rgba(${accentRgb}, 0.32)`,
              color: `rgba(${accentRgb}, 0.98)`,
            }}
          >
            {sourceBadge}
          </span>
        </div>

        {/* Offset Controls (-0.5s, {offsetSec}s, +0.5s) */}
        <div className="flex items-center gap-1">
          <div className="flex items-center rounded-full bg-white/[0.06] border border-white/10 p-0.5 font-mono tabular-nums">
            <motion.button
              type="button"
              whileTap={{ scale: SCALE.press }}
              transition={SPRING.press}
              onClick={() => onAdjustOffset(-500)}
              title="Delay lyrics by 0.5s"
              aria-label="Decrease lyric offset by 0.5 seconds"
              className="px-1.5 py-0.5 rounded-full text-[9.5px] text-zinc-300 hover:text-white hover:bg-white/10 transition-colors"
            >
              -0.5s
            </motion.button>
            <span
              className="px-1.5 text-[9.5px] text-zinc-200 min-w-[36px] text-center select-none"
              title="Current lyric sync offset"
            >
              {formatOffsetLabel(offsetMs)}
            </span>
            <motion.button
              type="button"
              whileTap={{ scale: SCALE.press }}
              transition={SPRING.press}
              onClick={() => onAdjustOffset(500)}
              title="Advance lyrics by 0.5s"
              aria-label="Increase lyric offset by 0.5 seconds"
              className="px-1.5 py-0.5 rounded-full text-[9.5px] text-zinc-300 hover:text-white hover:bg-white/10 transition-colors"
            >
              +0.5s
            </motion.button>
          </div>

          {onTranscribeWhisper && (
            <motion.button
              type="button"
              whileTap={{ scale: SCALE.press }}
              transition={SPRING.press}
              disabled={transcribing}
              onClick={() => void handleWhisperClick()}
              aria-label="AI Whisper transcribe lyrics"
              title="Nghe trực tiếp bài hát bằng AI Whisper (cần Groq API Key miễn phí trong ⚙️)"
              className="flex items-center gap-0.5 px-2 py-1 rounded-full border text-[9.5px] font-semibold transition-colors duration-150 bg-amber-500/15 text-amber-300 border-amber-400/30 hover:bg-amber-500/25 disabled:opacity-50"
            >
              <span>✨</span>
              <span>{transcribing ? "AI..." : "AI"}</span>
            </motion.button>
          )}

          <motion.button
            type="button"
            whileTap={{ scale: SCALE.press }}
            transition={SPRING.press}
            onClick={handleToggleSearch}
            aria-label="Manual lyric search"
            title="Search & pick custom lyrics"
            className={`flex items-center gap-1 px-2 py-1 rounded-full border text-[9.5px] font-medium transition-colors duration-150 ${
              showManualSearch
                ? "bg-white text-black border-white"
                : "bg-white/[0.06] text-zinc-300 border-white/10 hover:text-white hover:bg-white/12"
            }`}
          >
            <SearchIcon className="w-2.5 h-2.5" />
            <span>Fix</span>
          </motion.button>
        </div>
      </div>

      {whisperError && (
        <p className="text-[10px] text-amber-300/95 bg-amber-500/10 border border-amber-400/20 rounded-lg px-2 py-1 mb-1.5 shrink-0">
          {whisperError}
        </p>
      )}

      {/* Body: Manual Search Picker OR Apple Music Synced Lyrics */}
      <div className="flex-1 min-h-0 overflow-y-auto pr-1">
        <AnimatePresence mode="wait" initial={false}>
          {showManualSearch ? (
            <motion.div
              key="manual-search"
              initial={{ opacity: 0, filter: BLUR.icon, y: 3 }}
              animate={{ opacity: 1, filter: BLUR.none, y: 0 }}
              exit={{
                opacity: 0,
                filter: BLUR.icon,
                y: -3,
                transition: TRANSITION.panelOut,
              }}
              transition={TRANSITION.fade}
              className="space-y-2 pb-2"
            >
              <form
                onSubmit={(e) => void handleManualSearchSubmit(e)}
                className="flex items-center gap-1.5"
              >
                <input
                  type="text"
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="Song title & artist..."
                  autoFocus
                  className="flex-1 min-w-0 bg-white/[0.07] border border-white/12 rounded-lg px-2.5 py-1 text-[11px] text-white placeholder:text-zinc-500 focus:outline-none focus:border-white/30"
                />
                <motion.button
                  type="submit"
                  whileTap={{ scale: SCALE.press }}
                  transition={SPRING.press}
                  disabled={searching || !searchQuery.trim()}
                  className="px-2.5 py-1 rounded-lg text-[10.5px] font-semibold bg-white text-black hover:bg-zinc-200 disabled:opacity-50 transition-colors shrink-0"
                >
                  {searching ? "..." : "Search"}
                </motion.button>
              </form>

              {searchError && (
                <p className="text-[10.5px] text-rose-400 px-1">
                  {searchError}
                </p>
              )}

              {searching ? (
                <p className="text-[11px] text-zinc-500 text-center py-6">
                  Searching LRCLIB & NetEase...
                </p>
              ) : candidates.length > 0 ? (
                <div className="space-y-1">
                  {candidates.map((cand, idx) => (
                    <motion.button
                      key={`${cand.source_name}-${cand.title}-${cand.artist}-${idx}`}
                      type="button"
                      whileTap={{ scale: SCALE.choice }}
                      transition={SPRING.press}
                      disabled={applyingIdx !== null}
                      onClick={() => void handlePickCandidate(cand, idx)}
                      className="w-full text-left px-2.5 py-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.11] border border-white/[0.06] transition-colors flex items-center justify-between gap-2"
                    >
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-[11px] font-medium text-white">
                          {cand.title}
                        </p>
                        <p className="truncate text-[10px] text-zinc-400">
                          {cand.artist} • {formatDuration(cand.duration_ms)}
                        </p>
                        {cand.preview_lines && cand.preview_lines.length > 0 && (
                          <div className="mt-0.5 space-y-0.5">
                            {cand.preview_lines.slice(0, 2).map((line, lIdx) => (
                              <p
                                key={lIdx}
                                className="truncate text-[9.5px] italic text-zinc-400/85"
                              >
                                “{line}”
                              </p>
                            ))}
                          </div>
                        )}
                      </div>
                      <div className="flex items-center gap-1 shrink-0">
                        <span className="px-1.5 py-0.5 rounded bg-white/10 text-[9px] text-zinc-300 font-medium">
                          {cand.source_name}
                        </span>
                        {cand.lyrics.synced && (
                          <span
                            className="px-1 py-0.5 rounded text-[9px] font-semibold"
                            style={{
                              backgroundColor: `rgba(${accentRgb}, 0.2)`,
                              color: `rgb(${accentRgb})`,
                            }}
                          >
                            Sync
                          </span>
                        )}
                      </div>
                    </motion.button>
                  ))}
                </div>
              ) : hasSearched ? (
                <p className="text-[11px] text-zinc-500 text-center py-6">
                  No matching lyrics found. Try simpler keywords.
                </p>
              ) : (
                <p className="text-[10.5px] text-zinc-500 text-center py-6">
                  Search for the original song to replace & permanently save lyrics.
                </p>
              )}
            </motion.div>
          ) : (
            <motion.div
              key="lyrics-view"
              initial={{ opacity: 0, filter: BLUR.icon }}
              animate={{ opacity: 1, filter: BLUR.none }}
              exit={{
                opacity: 0,
                filter: BLUR.icon,
                transition: TRANSITION.panelOut,
              }}
              transition={TRANSITION.fade}
            >
              {loading || transcribing ? (
                <p className="text-xs text-zinc-400 text-center py-8">
                  {transcribing
                    ? "✨ Groq Whisper AI đang nghe & tách lời bài hát (~2s)..."
                    : "Fetching synced lyrics..."}
                </p>
              ) : lyrics?.synced && lyrics.lines.length > 0 ? (
                <div className="space-y-1.5 pb-8">
                  {lyrics.lines.map((line, i) => {
                    const isActive = i === activeIndex;
                    const isUpcoming = activeIndex >= 0 && i > activeIndex;
                    const dist =
                      activeIndex >= 0 ? Math.abs(i - activeIndex) : 0;
                    const isFar = activeIndex >= 0 && dist > 2;

                    return (
                      <div
                        key={`${line.time_ms}-${i}`}
                        className="group/row flex items-center gap-1"
                      >
                        <motion.button
                          type="button"
                          ref={isActive ? activeRef : null}
                          whileTap={{ scale: SCALE.choice }}
                          transition={SPRING.press}
                          onClick={() =>
                            onSeek(Math.max(0, line.time_ms - offsetMs))
                          }
                          className={`flex-1 min-w-0 text-left rounded-lg px-2.5 py-1 transition-all duration-200 ${
                            isActive
                              ? "text-white font-semibold text-[12.5px] bg-white/[0.10]"
                              : isUpcoming
                                ? `text-zinc-500 hover:text-zinc-200 text-[11.5px] ${isFar ? "opacity-55" : "opacity-85"}`
                                : "text-white/80 hover:text-white text-[11.5px]"
                          }`}
                          style={
                            isActive
                              ? {
                                  borderLeft: `2px solid #ffffff`,
                                  textShadow: `0 0 12px rgba(255, 255, 255, 0.55)`,
                                }
                              : undefined
                          }
                        >
                          {line.text}
                        </motion.button>
                        {onSyncToLine && (
                          <button
                            type="button"
                            onClick={() => onSyncToLine(line.time_ms)}
                            title="Khớp lời ngay tại câu đang hát này (1 chạm)"
                            aria-label="Sync lyrics to this line"
                            className="opacity-0 group-hover/row:opacity-100 shrink-0 px-1.5 py-0.5 rounded-md bg-white/10 hover:bg-white/20 text-[10px] text-amber-300 transition-opacity"
                          >
                            🎯
                          </button>
                        )}
                      </div>
                    );
                  })}
                </div>
              ) : lyrics?.plain_lyrics ? (
                <p className="text-[11px] text-zinc-300 whitespace-pre-line leading-relaxed pb-4">
                  {lyrics.plain_lyrics}
                </p>
              ) : (
                <div className="text-center py-6 space-y-2">
                  <p className="text-xs text-zinc-500">
                    Chưa có lời khớp chuẩn cho bài này.
                  </p>
                  <div className="flex items-center justify-center gap-3">
                    {onTranscribeWhisper && (
                      <button
                        type="button"
                        onClick={() => void handleWhisperClick()}
                        className="text-[10.5px] font-semibold px-2.5 py-1 rounded-full bg-amber-500/15 border border-amber-400/30 text-amber-300 hover:bg-amber-500/25 transition-colors"
                      >
                        ✨ Tạo lời bằng AI Whisper
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={handleToggleSearch}
                      className="text-[10.5px] font-medium underline underline-offset-2 text-zinc-300 hover:text-white transition-colors"
                    >
                      Tìm thủ công
                    </button>
                  </div>
                </div>
              )}
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </div>
  );
};
