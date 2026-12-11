import React, { useEffect, useRef } from "react";
import { motion } from "framer-motion";
import type { SyncedLyrics } from "../types/ipc";
import { SCALE, SPRING } from "../utils/motionTokens";

interface LyricsPanelProps {
  lyrics: SyncedLyrics | null;
  loading: boolean;
  activeIndex: number;
  accentRgb: string;
  onSeek: (ms: number) => void;
}

export const LyricsPanel: React.FC<LyricsPanelProps> = ({
  lyrics,
  loading,
  activeIndex,
  accentRgb,
  onSeek,
}) => {
  const activeRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    activeRef.current?.scrollIntoView({ behavior: "smooth", block: "center" });
  }, [activeIndex]);

  return (
    <div className="mt-2.5 pt-2.5 border-t border-white/10 h-[190px] overflow-y-auto pr-1 space-y-1.5">
      <div className="flex items-center justify-between text-[10px] text-zinc-400 pb-1">
        <span className="uppercase tracking-wider font-semibold">
          Full Synced Lyrics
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
              <motion.button
                key={`${line.time_ms}-${i}`}
                ref={isActive ? activeRef : null}
                whileTap={{ scale: SCALE.choice }}
                transition={SPRING.press}
                onClick={() => onSeek(line.time_ms)}
                className={`block w-full text-left rounded-lg px-2.5 py-1 transition-colors duration-150 ${
                  isActive
                    ? "text-white font-semibold text-xs bg-white/[0.09]"
                    : "text-zinc-500 hover:text-zinc-300 text-[11px]"
                }`}
                style={
                  isActive
                    ? { borderLeft: `2px solid rgb(${accentRgb})` }
                    : undefined
                }
              >
                {line.text}
              </motion.button>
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
    </div>
  );
};
