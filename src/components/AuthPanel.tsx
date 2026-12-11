import React, { useState } from "react";
import { motion } from "framer-motion";
import { ipc, isTauriRuntime, type AuthStatus } from "../types/ipc";
import { SoundCloudIcon, SpotifyIcon } from "./Icons";

interface AuthPanelProps {
  spotifyConnected: boolean;
  soundcloudConnected: boolean;
  onAuthUpdated: (status: AuthStatus) => void;
}

export const AuthPanel: React.FC<AuthPanelProps> = ({
  spotifyConnected,
  soundcloudConnected,
  onAuthUpdated,
}) => {
  const [spotifyClientId, setSpotifyClientId] = useState("");
  const [soundcloudToken, setSoundcloudToken] = useState("");
  const [busy, setBusy] = useState<"spotify" | "soundcloud" | null>(null);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);

  const handleConnectSpotify = async () => {
    if (!isTauriRuntime()) return;
    setBusy("spotify");
    setStatusMsg("Opening Spotify OAuth2 PKCE in browser...");
    try {
      const status = await ipc.startSpotifyAuth(spotifyClientId);
      onAuthUpdated(status);
      setStatusMsg("Spotify connected & stored in OS keyring.");
    } catch (err) {
      setStatusMsg(String(err));
    } finally {
      setBusy(null);
    }
  };

  const handleConnectSoundCloud = async () => {
    if (!isTauriRuntime()) return;
    setBusy("soundcloud");
    setStatusMsg("Configuring SoundCloud client...");
    try {
      const token = soundcloudToken.trim() ? soundcloudToken.trim() : null;
      const status = await ipc.saveSoundcloudToken(token);
      onAuthUpdated(status);
      setStatusMsg(
        token
          ? "SoundCloud OAuth token saved to OS keyring."
          : "SoundCloud public client_id auto-discovered."
      );
    } catch (err) {
      setStatusMsg(String(err));
    } finally {
      setBusy(null);
    }
  };

  const handleLogout = async (source: "spotify" | "soundcloud") => {
    if (!isTauriRuntime()) return;
    setBusy(source);
    try {
      const status = await ipc.logoutProvider(source);
      onAuthUpdated(status);
      setStatusMsg(`Disconnected ${source}.`);
    } catch (err) {
      setStatusMsg(String(err));
    } finally {
      setBusy(null);
    }
  };

  return (
    <motion.div
      initial={{ opacity: 0, y: -6 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, y: -6 }}
      transition={{ duration: 0.2 }}
      className="mt-2.5 pt-2.5 border-t border-white/10 text-xs text-zinc-200 space-y-2.5"
    >
      {/* Spotify PKCE */}
      <div className="rounded-xl bg-white/[0.04] border border-white/10 p-2.5 space-y-1.5">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-1.5 font-medium text-[11px]">
            <SpotifyIcon className="w-3.5 h-3.5 text-spotify" />
            <span>Spotify (PKCE)</span>
          </div>
          {spotifyConnected ? (
            <button
              onClick={() => handleLogout("spotify")}
              disabled={busy !== null}
              className="text-[10px] text-rose-400 hover:text-rose-300"
            >
              Disconnect
            </button>
          ) : (
            <span className="text-[10px] text-zinc-500">Not connected</span>
          )}
        </div>
        {!spotifyConnected && (
          <div className="flex gap-1.5">
            <input
              type="text"
              value={spotifyClientId}
              onChange={(e) => setSpotifyClientId(e.target.value)}
              placeholder="Spotify App Client ID"
              className="flex-1 rounded-lg bg-zinc-900/90 border border-white/10 px-2 py-1 text-[11px] text-white placeholder:text-zinc-500 focus:outline-none focus:border-spotify/60"
            />
            <button
              onClick={handleConnectSpotify}
              disabled={busy !== null || !spotifyClientId.trim()}
              className="px-2.5 py-1 rounded-lg bg-spotify text-black font-semibold text-[11px] hover:brightness-110 transition disabled:opacity-40"
            >
              {busy === "spotify" ? "..." : "Login"}
            </button>
          </div>
        )}
      </div>

      {/* SoundCloud */}
      <div className="rounded-xl bg-white/[0.04] border border-white/10 p-2.5 space-y-1.5">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-1.5 font-medium text-[11px]">
            <SoundCloudIcon className="w-3.5 h-3.5 text-soundcloud" />
            <span>SoundCloud</span>
          </div>
          {soundcloudConnected ? (
            <button
              onClick={() => handleLogout("soundcloud")}
              disabled={busy !== null}
              className="text-[10px] text-rose-400 hover:text-rose-300"
            >
              Disconnect
            </button>
          ) : (
            <span className="text-[10px] text-zinc-500">Auto or OAuth</span>
          )}
        </div>
        {!soundcloudConnected && (
          <div className="flex gap-1.5">
            <input
              type="password"
              value={soundcloudToken}
              onChange={(e) => setSoundcloudToken(e.target.value)}
              placeholder="Optional OAuth token (blank = auto)"
              className="flex-1 rounded-lg bg-zinc-900/90 border border-white/10 px-2 py-1 text-[11px] text-white placeholder:text-zinc-500 focus:outline-none focus:border-soundcloud/60"
            />
            <button
              onClick={handleConnectSoundCloud}
              disabled={busy !== null}
              className="px-2.5 py-1 rounded-lg bg-soundcloud text-white font-semibold text-[11px] hover:brightness-110 transition disabled:opacity-40"
            >
              {busy === "soundcloud" ? "..." : "Connect"}
            </button>
          </div>
        )}
      </div>

      {statusMsg && (
        <p className="text-[10px] text-zinc-400 truncate" title={statusMsg}>
          {statusMsg}
        </p>
      )}
    </motion.div>
  );
};
