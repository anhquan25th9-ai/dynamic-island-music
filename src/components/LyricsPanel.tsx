import React, { useEffect, useMemo, useRef, useState } from "react";
import { motion } from "framer-motion";
import {
  ipc,
  isTauriRuntime,
  type SyncedLyrics,
  type Track,
} from "../types/ipc";

interface LyricsPanelProps {
  track: Track | null;
  progressMs: number;
  accentRgb: string;
  onSeek: (ms: number) => void;
}

const DEMO_LYRICS: Record<string, SyncedLyrics> = {
  "sp-1": {
    track_key: "blinding-lights",
    synced: true,
    plain_lyrics: null,
    lines: [
      { time_ms: 0, text: "Yeah, I've been tryna call" },
      { time_ms: 28000, text: "I've been on my own for long enough" },
      { time_ms: 52000, text: "Maybe you can show me how to love, maybe" },
      { time_ms: 63000, text: "I said, ooh, I'm blinded by the lights" },
      { time_ms: 70000, text: "No, I can't sleep until I feel your touch" },
      { time_ms: 78000, text: "I said, ooh, I'm drowning in the night" },
      { time_ms: 86000, text: "Oh, when I'm like this, you're the one I trust" },
      { time_ms: 95000, text: "Hey, hey, hey..." },
    ],
  },
  "sc-1": {
    track_key: "nightcall",
    synced: true,
    plain_lyrics: null,
    lines: [
      { time_ms: 0, text: "I'm giving you a night call to tell you how I feel" },
      { time_ms: 30000, text: "We'll go all, all, all night long" },
      { time_ms: 50000, text: "There's something inside you" },
      { time_ms: 58000, text: "It's hard to explain" },
      { time_ms: 66000, text: "They're talking about you, boy" },
      { time_ms: 74000, text: "But you're still the same" },
    ],
  },
};

export const LyricsPanel: React.FC<LyricsPanelProps> = ({
  track,
  progressMs,
  accentRgb,
  onSeek,
}) => {
  const [lyrics, setLyrics] = useState<SyncedLyrics | null>(null);
  const [loading, setLoading] = useState(false);
  const activeRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    if (!track) {
      setLyrics(null);
      return;
    }

    if (!isTauriRuntime()) {
      setLyrics(
        DEMO_LYRICS[track.id] ?? {
          track_key: track.id,
          synced: true,
          plain_lyrics: null,
          lines: [
            { time_ms: 0, text: `♪ ${track.title} — ${track.artist}` },
            { time_ms: 15000, text: "Synced lyrics powered by LRCLIB" },
            { time_ms: 45000, text: "Click any line to seek playback" },
          ],
        }
      );
      return;
    }

    let cancelled = false;
    setLoading(true);
    void ipc
      .getLyrics(track.title, track.artist, track.duration_ms)
      .then((res) => {
        if (!cancelled) setLyrics(res);
      })
      .catch(() => {
        if (!cancelled) setLyrics(null);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [track?.id]);

  const activeIndex = useMemo(() => {
    if (!lyrics?.synced || lyrics.lines.length === 0) return -1;
    let idx = 0;
    for (let i = 0; i < lyrics.lines.length; i++) {
      if (progressMs >= lyrics.lines[i].time_ms) {
        idx = i;
      } else {
        break;
      }
    }
    return idx;
  }, [lyrics, progressMs]);

  useEffect(() => {
    activeRef.current?.scrollIntoView({ behavior: "smooth", block: "center" });
  }, [activeIndex]);

  return (
    <motion.div
      initial={{ opacity: 0, y: -6 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, y: -6 }}
      transition={{ duration: 0.18 }}
      className="mt-2.5 pt-2.5 border-t border-white/10 h-[190px] overflow-y-auto pr-1 space-y-1.5"
    >
      <div className="flex items-center justify-between text-[10px] text-zinc-400 pb-1">
        <span className="uppercase tracking-wider font-semibold">
          Synced Lyrics
        </span>
        <span>LRCLIB</span>
      </div>

      {loading ? (
        <p className="text-xs text-zinc-500 text-center py-8">
          Fetching synced lyrics...
        </p>
      ) : lyrics?.synced && lyrics.lines.length > 0 ? (
        <div className="space-y-1.5 pb-6">
          {lyrics.lines.map((line, i) => {
            const isActive = i === activeIndex;
            return (
              <button
                key={`${line.time_ms}-${i}`}
                ref={isActive ? activeRef : null}
                onClick={() => onSeek(line.time_ms)}
                className={`block w-full text-left rounded-lg px-2 py-1 transition ${
                  isActive
                    ? "text-white font-semibold text-xs bg-white/[0.08]"
                    : "text-zinc-500 hover:text-zinc-300 text-[11px]"
                }`}
                style={
                  isActive
                    ? { borderLeft: `2px solid rgb(${accentRgb})` }
                    : undefined
                }
              >
                {line.text}
              </button>
            );
          })}
        </div>
      ) : lyrics?.plain_lyrics ? (
        <p className="text-[11px] text-zinc-300 whitespace-pre-line leading-relaxed">
          {lyrics.plain_lyrics}
        </p>
      ) : (
        <p className="text-xs text-zinc-500 text-center py-8">
          No synced lyrics available for this track.
        </p>
      )}
    </motion.div>
  );
};
