import React, { useRef, useState } from "react";
import { motion } from "framer-motion";
import {
  ipc,
  isTauriRuntime,
  type SearchResults,
  type Track,
} from "../types/ipc";
import { PlayIcon, SearchIcon, SoundCloudIcon, SpotifyIcon } from "./Icons";
import {
  ART_BLINDING,
  ART_LOFI,
  ART_MIDNIGHT,
  ART_NIGHTCALL,
} from "../utils/demoArtwork";

interface QuickSearchPanelProps {
  onPlayTrack: (track: Track) => void;
}

const DEMO_SEARCH_CATALOG: Track[] = [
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
];

export const QuickSearchPanel: React.FC<QuickSearchPanelProps> = ({
  onPlayTrack,
}) => {
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<SearchResults>({
    spotify: [],
    soundcloud: [],
  });
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const searchSeqRef = useRef(0);

  const runSearch = async (rawQuery: string) => {
    const q = rawQuery.trim();
    if (!q) return;
    const seq = ++searchSeqRef.current;
    setQuery(q);
    setSearchError(null);

    // Direct SoundCloud URL paste -> resolve & play immediately
    if (q.toLowerCase().includes("soundcloud.com/")) {
      if (!isTauriRuntime()) {
        onPlayTrack(DEMO_SEARCH_CATALOG[2]);
        return;
      }

      setSearching(true);
      try {
        const resolved = await ipc.resolveSoundcloudUrl(q);
        if (searchSeqRef.current !== seq) return;
        onPlayTrack(resolved);
      } catch (err) {
        if (searchSeqRef.current !== seq) return;
        setSearchError(
          `Không thể mở link SoundCloud: ${err instanceof Error ? err.message : String(err)}`
        );
      } finally {
        if (searchSeqRef.current === seq) {
          setSearching(false);
        }
      }
      return;
    }

    if (!isTauriRuntime()) {
      const lower = q.toLowerCase();
      const filtered = DEMO_SEARCH_CATALOG.filter(
        (t) =>
          t.title.toLowerCase().includes(lower) ||
          t.artist.toLowerCase().includes(lower)
      );
      const list = filtered.length > 0 ? filtered : DEMO_SEARCH_CATALOG;
      setResults({
        spotify: list.filter((t) => t.source === "spotify"),
        soundcloud: list.filter((t) => t.source === "soundcloud"),
      });
      return;
    }

    setSearching(true);
    try {
      const res = await ipc.searchAll(q);
      if (searchSeqRef.current !== seq) return;
      setResults(res);
      if (res.spotify.length === 0 && res.soundcloud.length === 0) {
        setSearchError("Không tìm thấy bài hát. Thử từ khóa khác nhé.");
      }
    } catch (err) {
      if (searchSeqRef.current !== seq) return;
      setSearchError(err instanceof Error ? err.message : String(err));
    } finally {
      if (searchSeqRef.current === seq) {
        setSearching(false);
      }
    }
  };

  const handleSearch = async (e: React.FormEvent) => {
    e.preventDefault();
    await runSearch(query);
  };

  const combined = [...results.spotify, ...results.soundcloud];

  return (
    <motion.div
      initial={{ opacity: 0, y: -6 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, y: -6 }}
      transition={{ duration: 0.18 }}
      className="mt-2.5 pt-2.5 border-t border-white/10 space-y-2 h-[190px] flex flex-col"
    >
      <form onSubmit={handleSearch} className="flex items-center gap-1.5">
        <div className="relative flex-1">
          <SearchIcon className="w-3.5 h-3.5 text-zinc-500 absolute left-2.5 top-1/2 -translate-y-1/2" />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search or paste SoundCloud URL..."
            autoFocus
            className="w-full rounded-xl bg-zinc-900/90 border border-white/10 pl-8 pr-2.5 py-1.5 text-xs text-white placeholder:text-zinc-500 focus:outline-none focus:border-white/30"
          />
        </div>
        <button
          type="submit"
          disabled={searching}
          className="px-3 py-1.5 rounded-xl bg-white text-black text-[11px] font-semibold hover:bg-zinc-200 transition disabled:opacity-40"
        >
          {searching ? "..." : "Go"}
        </button>
      </form>

      <div className="flex-1 overflow-y-auto space-y-1 pr-1">
        {searchError ? (
          <p className="text-[11px] text-amber-400 text-center py-8">
            {searchError}
          </p>
        ) : combined.length === 0 ? (
          <div className="py-4 space-y-2.5 text-center">
            <p className="text-[11px] text-zinc-400">
              Chọn nhanh hoặc gõ tên bài hát bất kỳ để phát ngay:
            </p>
            <div className="flex flex-wrap justify-center gap-1.5">
              {["Sơn Tùng", "Lofi Chill", "The Weeknd", "Nightcall", "V-Pop"].map(
                (chip) => (
                  <button
                    key={chip}
                    type="button"
                    onClick={() => void runSearch(chip)}
                    className="px-2.5 py-1 rounded-full bg-white/[0.06] hover:bg-white/15 border border-white/10 text-[10px] text-zinc-200 transition-colors"
                  >
                    {chip}
                  </button>
                )
              )}
            </div>
          </div>
        ) : (
          combined.map((item) => (
            <button
              key={`${item.source}-${item.id}`}
              type="button"
              onClick={() => onPlayTrack(item)}
              className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-lg hover:bg-white/[0.08] transition text-left group"
            >
              <div className="flex items-center gap-2 min-w-0">
                {item.cover_url ? (
                  <img
                    src={item.cover_url}
                    alt={item.title}
                    className="w-7 h-7 rounded-lg object-cover shrink-0 border border-white/10"
                  />
                ) : item.source === "spotify" ? (
                  <SpotifyIcon className="w-3.5 h-3.5 text-spotify shrink-0" />
                ) : (
                  <SoundCloudIcon className="w-3.5 h-3.5 text-soundcloud shrink-0" />
                )}
                <div className="min-w-0">
                  <p className="text-[11px] font-medium text-zinc-100 truncate">
                    {item.title}
                  </p>
                  <p className="text-[10px] text-zinc-400 truncate">
                    {item.artist}
                  </p>
                </div>
              </div>
              <PlayIcon className="w-3.5 h-3.5 text-zinc-500 group-hover:text-white shrink-0" />
            </button>
          ))
        )}
      </div>
    </motion.div>
  );
};
