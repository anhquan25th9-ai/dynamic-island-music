import { useEffect, useMemo, useState } from "react";
import {
  ipc,
  isTauriRuntime,
  type SyncedLyrics,
  type Track,
} from "../types/ipc";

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

export function useLiveLyrics(track: Track | null, progressMs: number) {
  const [lyrics, setLyrics] = useState<SyncedLyrics | null>(null);
  const [loading, setLoading] = useState(false);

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
            { time_ms: 45000, text: "Hover pill to explore controls" },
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

  const activeLine =
    activeIndex >= 0 && lyrics?.lines[activeIndex]
      ? lyrics.lines[activeIndex]
      : null;

  return { lyrics, loading, activeIndex, activeLine };
}
