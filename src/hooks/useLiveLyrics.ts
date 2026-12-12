import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ipc,
  isTauriRuntime,
  type LyricLine,
  type LyricSearchCandidate,
  type SyncedLyrics,
  type Track,
} from "../types/ipc";

const DEMO_LYRICS: Record<string, SyncedLyrics> = {
  "sp-1": {
    track_key: "blinding-lights",
    synced: true,
    plain_lyrics: null,
    offset_ms: 0,
    source_name: "LRCLIB",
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
    offset_ms: 0,
    source_name: "LRCLIB",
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

export interface LiveLyricsResult {
  lyrics: SyncedLyrics | null;
  loading: boolean;
  transcribing: boolean;
  activeIndex: number;
  activeLine: LyricLine | null;
  nextLine: LyricLine | null;
  lineProgress: number;
  offsetMs: number;
  adjustOffset: (deltaMs: number) => void;
  syncToLine: (lineTimeMs: number) => void;
  searchManual: (query: string) => Promise<LyricSearchCandidate[]>;
  applyManualLyrics: (candidate: LyricSearchCandidate) => Promise<void>;
  transcribeWithWhisper: () => Promise<void>;
}

export function useLiveLyrics(
  track: Track | null,
  progressMs: number
): LiveLyricsResult {
  const [lyrics, setLyrics] = useState<SyncedLyrics | null>(null);
  const [loading, setLoading] = useState(false);
  const [transcribing, setTranscribing] = useState(false);
  const [offsetMs, setOffsetMs] = useState(0);

  useEffect(() => {
    if (!track) {
      setLyrics(null);
      setOffsetMs(0);
      return;
    }

    if (!isTauriRuntime()) {
      const demo = DEMO_LYRICS[track.id] ?? {
        track_key: track.id,
        synced: true,
        plain_lyrics: null,
        offset_ms: 0,
        source_name: "LRCLIB",
        lines: [
          { time_ms: 0, text: `♪ ${track.title} — ${track.artist}` },
          { time_ms: 15000, text: "Synced lyrics powered by LRCLIB" },
          { time_ms: 45000, text: "Hover pill to explore controls" },
        ],
      };
      setLyrics(demo);
      setOffsetMs(demo.offset_ms);
      return;
    }

    let cancelled = false;
    setLoading(true);
    setOffsetMs(0);
    void ipc
      .getLyrics(track.id, track.title, track.artist, track.duration_ms)
      .then((res) => {
        if (!cancelled) {
          setLyrics(res);
          setOffsetMs(res.offset_ms ?? 0);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setLyrics(null);
          setOffsetMs(0);
        }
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
    const effectiveMs = progressMs + offsetMs;
    let idx = -1;
    for (let i = 0; i < lyrics.lines.length; i++) {
      if (effectiveMs >= lyrics.lines[i].time_ms) {
        idx = i;
      } else {
        break;
      }
    }
    return idx;
  }, [lyrics, progressMs, offsetMs]);

  const activeLine =
    activeIndex >= 0 && lyrics?.lines[activeIndex]
      ? lyrics.lines[activeIndex]
      : null;

  const nextLine =
    lyrics?.synced && lyrics.lines[activeIndex + 1]
      ? lyrics.lines[activeIndex + 1]
      : null;

  const lineProgress = useMemo(() => {
    if (!activeLine) return 0;
    const effectiveMs = Math.max(0, progressMs + offsetMs);
    const startMs = activeLine.time_ms;
    const fallbackEnd =
      track?.duration_ms && track.duration_ms > startMs
        ? track.duration_ms
        : startMs + 4000;
    const endMs = nextLine ? nextLine.time_ms : fallbackEnd;
    const span = Math.max(250, endMs - startMs);
    return Math.min(1, Math.max(0, (effectiveMs - startMs) / span));
  }, [activeLine, nextLine, progressMs, offsetMs, track?.duration_ms]);

  const trackId = track?.id ?? null;

  const adjustOffset = useCallback(
    (deltaMs: number) => {
      setOffsetMs((prev) => {
        const next = prev + deltaMs;
        setLyrics((curr) => (curr ? { ...curr, offset_ms: next } : curr));
        if (isTauriRuntime() && trackId) {
          void ipc.saveLyricOffset(trackId, next).catch(() => {});
        }
        return next;
      });
    },
    [trackId]
  );

  const syncToLine = useCallback(
    (lineTimeMs: number) => {
      const next = Math.round(lineTimeMs - progressMs);
      setOffsetMs(next);
      setLyrics((curr) => (curr ? { ...curr, offset_ms: next } : curr));
      if (isTauriRuntime() && trackId) {
        void ipc.saveLyricOffset(trackId, next).catch(() => {});
      }
    },
    [progressMs, trackId]
  );

  const searchManual = useCallback(
    async (query: string): Promise<LyricSearchCandidate[]> => {
      const q = query.trim();
      if (!q) return [];

      if (!isTauriRuntime()) {
        return Object.entries(DEMO_LYRICS).map(([key, item]) => ({
          title: key === "sp-1" ? "Blinding Lights" : "Nightcall",
          artist: key === "sp-1" ? "The Weeknd" : "Kavinsky",
          duration_ms: key === "sp-1" ? 200_040 : 258_000,
          source_name: item.source_name ?? "LRCLIB",
          lyrics: item,
        }));
      }

      return ipc.searchLyricsManual(q);
    },
    []
  );

  const applyManualLyrics = useCallback(
    async (candidate: LyricSearchCandidate): Promise<void> => {
      const updated: SyncedLyrics = {
        ...candidate.lyrics,
        offset_ms: 0,
        source_name: candidate.source_name || "Custom",
      };
      setLyrics(updated);
      setOffsetMs(0);
      if (isTauriRuntime() && trackId) {
        await ipc.saveCustomLyrics(trackId, updated, 0);
      }
    },
    [trackId]
  );

  const transcribeWithWhisper = useCallback(async (): Promise<void> => {
    if (!trackId) return;
    if (!isTauriRuntime()) {
      throw new Error("Groq Whisper AI chỉ chạy trong bản desktop .exe");
    }
    setTranscribing(true);
    try {
      const res = await ipc.transcribeLyricsWhisper(trackId);
      setLyrics(res);
      setOffsetMs(res.offset_ms ?? 0);
    } finally {
      setTranscribing(false);
    }
  }, [trackId]);

  return {
    lyrics,
    loading,
    transcribing,
    activeIndex,
    activeLine,
    nextLine,
    lineProgress,
    offsetMs,
    adjustOffset,
    syncToLine,
    searchManual,
    applyManualLyrics,
    transcribeWithWhisper,
  };
}
