import React, { useEffect, useState } from "react";
import { motion } from "framer-motion";
import {
  ipc,
  isTauriRuntime,
  type QueueState,
  type Track,
} from "../types/ipc";
import { PlayIcon, SoundCloudIcon, SpotifyIcon } from "./Icons";
import { ART_LOFI, ART_MIDNIGHT } from "../utils/demoArtwork";

interface QueuePanelProps {
  onPlayTrack: (track: Track) => void;
}

const DEMO_QUEUE: Track[] = [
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

export const QueuePanel: React.FC<QueuePanelProps> = ({ onPlayTrack }) => {
  const [queue, setQueue] = useState<QueueState>({
    current: null,
    up_next: [],
  });

  useEffect(() => {
    if (!isTauriRuntime()) {
      setQueue({ current: null, up_next: DEMO_QUEUE });
      return;
    }
    void ipc
      .getQueue()
      .then(setQueue)
      .catch(() => {});
  }, []);

  return (
    <motion.div
      initial={{ opacity: 0, y: -6 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, y: -6 }}
      transition={{ duration: 0.18 }}
      className="mt-2.5 pt-2.5 border-t border-white/10 h-[190px] flex flex-col"
    >
      <div className="flex items-center justify-between text-[10px] text-zinc-400 pb-1.5">
        <span className="uppercase tracking-wider font-semibold">Up Next</span>
        <span>{queue.up_next.length} tracks</span>
      </div>

      <div className="flex-1 overflow-y-auto space-y-1 pr-1">
        {queue.up_next.length === 0 ? (
          <p className="text-[11px] text-zinc-500 text-center py-8">
            Queue is empty.
          </p>
        ) : (
          queue.up_next.map((item, idx) => (
            <button
              key={`${item.id}-${idx}`}
              onClick={() => onPlayTrack(item)}
              className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-lg hover:bg-white/[0.08] transition text-left group"
            >
              <div className="flex items-center gap-2 min-w-0">
                <span className="text-[10px] font-mono text-zinc-500 w-3">
                  {idx + 1}
                </span>
                {item.cover_url ? (
                  <img
                    src={item.cover_url}
                    alt={item.title}
                    className="w-7 h-7 rounded-lg object-cover shrink-0 border border-white/10"
                  />
                ) : item.source === "spotify" ? (
                  <SpotifyIcon className="w-3 h-3 text-spotify shrink-0" />
                ) : (
                  <SoundCloudIcon className="w-3 h-3 text-soundcloud shrink-0" />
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
