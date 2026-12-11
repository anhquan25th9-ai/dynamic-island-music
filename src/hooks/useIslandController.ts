import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  ipc,
  isTauriRuntime,
  type AuthStatus,
  type IslandBounds,
  type MusicSource,
  type PlayerState,
  type SyncProgressEvent,
} from "../types/ipc";

import {
  ART_BLINDING,
  ART_LOFI,
  ART_MIDNIGHT,
  ART_NIGHTCALL,
} from "../utils/demoArtwork";

const DEMO_TRACKS: Record<MusicSource, PlayerState["track"][]> = {
  spotify: [
    {
      id: "sp-1",
      source: "spotify",
      title: "Blinding Lights (Remastered)",
      artist: "The Weeknd",
      album: "After Hours",
      duration_ms: 200_040,
      cover_url: ART_BLINDING,
      isrc: "USUG11904206",
      stream_url: null,
      external_url: null,
    },
    {
      id: "sp-2",
      source: "spotify",
      title: "Midnight City",
      artist: "M83",
      album: "Hurry Up, We're Dreaming",
      duration_ms: 243_000,
      cover_url: ART_MIDNIGHT,
      isrc: "FR9W11100547",
      stream_url: null,
      external_url: null,
    },
  ],
  soundcloud: [
    {
      id: "sc-1",
      source: "soundcloud",
      title: "Nightcall (Synthwave Remix)",
      artist: "Kavinsky",
      album: null,
      duration_ms: 258_000,
      cover_url: ART_NIGHTCALL,
      isrc: null,
      stream_url: null,
      external_url: null,
    },
    {
      id: "sc-2",
      source: "soundcloud",
      title: "Lofi Rain & Coffee Beats",
      artist: "Tokyo Chill Club",
      album: null,
      duration_ms: 194_000,
      cover_url: ART_LOFI,
      isrc: null,
      stream_url: null,
      external_url: null,
    },
  ],
};

const INITIAL_STATE: PlayerState = isTauriRuntime()
  ? {
      active_source: "spotify",
      is_playing: false,
      is_liked: false,
      track: null,
      progress_ms: 0,
      volume_percent: 80,
      spotify_connected: false,
      soundcloud_connected: false,
      error: null,
    }
  : {
      active_source: "spotify",
      is_playing: true,
      is_liked: false,
      track: DEMO_TRACKS.spotify[0],
      progress_ms: 64_000,
      volume_percent: 82,
      spotify_connected: true,
      soundcloud_connected: true,
      error: null,
    };

export function useIslandController() {
  const [playerState, setPlayerState] = useState<PlayerState>(INITIAL_STATE);
  const [syncProgress, setSyncProgress] = useState<SyncProgressEvent | null>(
    null
  );
  const [isHovered, setIsHovered] = useState(false);
  const [isPeeking, setIsPeeking] = useState(false);
  const lastTrackIdRef = useRef<string | null>(null);
  const peekTimerRef = useRef<number | null>(null);

  const triggerTrackPeek = useCallback(() => {
    setIsPeeking(true);
    if (peekTimerRef.current) {
      window.clearTimeout(peekTimerRef.current);
    }
    peekTimerRef.current = window.setTimeout(() => {
      setIsPeeking(false);
    }, 3200);
  }, []);

  useEffect(() => {
    if (!isTauriRuntime()) return;

    void ipc
      .getPlayerState()
      .then((state) => {
        setPlayerState(state);
        lastTrackIdRef.current = state.track?.id ?? null;
      })
      .catch(() => {});

    const unlistenPromises = [
      listen<PlayerState>("player_state_changed", (event) => {
        const next = event.payload;
        setPlayerState(next);
        const nextId = next.track?.id ?? null;
        if (nextId && nextId !== lastTrackIdRef.current) {
          lastTrackIdRef.current = nextId;
          triggerTrackPeek();
        }
      }),
      listen<SyncProgressEvent>("sync_progress", (event) => {
        setSyncProgress(event.payload);
      }),
      listen<boolean>("island_hover_changed", (event) => {
        setIsHovered(event.payload);
      }),
    ];

    return () => {
      unlistenPromises.forEach((p) => {
        void p.then((fn) => fn());
      });
      if (peekTimerRef.current) {
        window.clearTimeout(peekTimerRef.current);
      }
    };
  }, [triggerTrackPeek]);

  // Smooth 1s local progress interpolation while playing
  useEffect(() => {
    if (!playerState.is_playing || !playerState.track) return;
    const timer = window.setInterval(() => {
      setPlayerState((prev) => {
        if (!prev.is_playing || !prev.track) return prev;
        const nextMs = Math.min(
          prev.progress_ms + 500,
          prev.track.duration_ms
        );
        return { ...prev, progress_ms: nextMs };
      });
    }, 500);
    return () => window.clearInterval(timer);
  }, [playerState.is_playing, playerState.track?.id]);

  const reportBounds = useCallback((bounds: IslandBounds) => {
    if (!isTauriRuntime()) return;
    void ipc.updateIslandBounds(bounds).catch(() => {});
  }, []);

  const togglePlay = useCallback(async () => {
    if (!isTauriRuntime()) {
      setPlayerState((p) => ({ ...p, is_playing: !p.is_playing }));
      return;
    }
    try {
      const next = await ipc.togglePlay();
      setPlayerState(next);
    } catch (err) {
      setPlayerState((p) => ({ ...p, error: String(err) }));
    }
  }, []);

  const nextTrack = useCallback(async () => {
    if (!isTauriRuntime()) {
      setPlayerState((p) => {
        const list = DEMO_TRACKS[p.active_source];
        const idx = list.findIndex((t) => t?.id === p.track?.id);
        const nextItem = list[(idx + 1) % list.length];
        return { ...p, track: nextItem, progress_ms: 0, is_playing: true };
      });
      triggerTrackPeek();
      return;
    }
    try {
      const next = await ipc.nextTrack();
      setPlayerState(next);
    } catch (err) {
      setPlayerState((p) => ({ ...p, error: String(err) }));
    }
  }, [triggerTrackPeek]);

  const prevTrack = useCallback(async () => {
    if (!isTauriRuntime()) {
      setPlayerState((p) => {
        const list = DEMO_TRACKS[p.active_source];
        const idx = list.findIndex((t) => t?.id === p.track?.id);
        const prevItem = list[(idx - 1 + list.length) % list.length];
        return { ...p, track: prevItem, progress_ms: 0, is_playing: true };
      });
      triggerTrackPeek();
      return;
    }
    try {
      const next = await ipc.prevTrack();
      setPlayerState(next);
    } catch (err) {
      setPlayerState((p) => ({ ...p, error: String(err) }));
    }
  }, [triggerTrackPeek]);

  const seek = useCallback(async (positionMs: number) => {
    setPlayerState((p) => ({ ...p, progress_ms: positionMs }));
    if (!isTauriRuntime()) return;
    const next = await ipc.seek(Math.round(positionMs));
    setPlayerState(next);
  }, []);

  const setVolume = useCallback(async (volumePercent: number) => {
    setPlayerState((p) => ({ ...p, volume_percent: volumePercent }));
    if (!isTauriRuntime()) return;
    const next = await ipc.setVolume(Math.round(volumePercent));
    setPlayerState(next);
  }, []);

  const switchSource = useCallback(async (source: MusicSource) => {
    if (!isTauriRuntime()) {
      setPlayerState((p) => ({
        ...p,
        active_source: source,
        track: DEMO_TRACKS[source][0],
        progress_ms: 32_000,
        is_playing: true,
      }));
      return;
    }
    setPlayerState((p) => ({ ...p, active_source: source }));
    const next = await ipc.switchSource(source);
    setPlayerState(next);
  }, []);

  const applyAuthStatus = useCallback((status: AuthStatus) => {
    setPlayerState((p) => ({
      ...p,
      spotify_connected: status.spotify_connected,
      soundcloud_connected: status.soundcloud_connected,
    }));
  }, []);

  const toggleLike = useCallback(async () => {
    if (!isTauriRuntime()) {
      setPlayerState((p) => ({ ...p, is_liked: !p.is_liked }));
      return;
    }
    const next = await ipc.toggleLike();
    setPlayerState(next);
  }, []);

  const playTrack = useCallback(
    async (track: NonNullable<PlayerState["track"]>) => {
      if (!isTauriRuntime()) {
        const cover =
          track.cover_url ??
          (track.source === "spotify" ? ART_BLINDING : ART_NIGHTCALL);
        setPlayerState((p) => ({
          ...p,
          active_source: track.source,
          track: { ...track, cover_url: cover },
          progress_ms: 0,
          is_playing: true,
          is_liked: false,
        }));
        triggerTrackPeek();
        return;
      }
      try {
        const next = await ipc.playTrack(track);
        setPlayerState(next);
      } catch (err) {
        setPlayerState((p) => ({
          ...p,
          is_playing: false,
          error: String(err),
        }));
      }
    },
    [triggerTrackPeek]
  );

  const smartFallbackSwitch = useCallback(async () => {
    if (!isTauriRuntime()) {
      setPlayerState((p) => {
        const nextSource: MusicSource =
          p.active_source === "spotify" ? "soundcloud" : "spotify";
        return {
          ...p,
          active_source: nextSource,
          track: DEMO_TRACKS[nextSource][0],
          progress_ms: p.progress_ms,
          is_playing: true,
        };
      });
      return;
    }
    try {
      const next = await ipc.smartFallbackSwitch();
      setPlayerState(next);
    } catch (err) {
      setPlayerState((p) => ({ ...p, error: String(err) }));
    }
  }, []);

  return {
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
  };
}
