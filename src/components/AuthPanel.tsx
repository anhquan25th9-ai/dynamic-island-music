import React, { useEffect, useState } from "react";
import { motion } from "framer-motion";
import {
  ipc,
  isTauriRuntime,
  type AuthStatus,
  type IslandAlignment,
} from "../types/ipc";
import { SCALE, SPRING } from "../utils/motionTokens";
import { SoundCloudIcon, SpotifyIcon } from "./Icons";

export type IslandTheme = "mesh" | "obsidian" | "oled" | "frosted" | "ghost";

export interface IslandAppearance {
  theme: IslandTheme;
  opacity: number;
  align: IslandAlignment;
  clickThrough?: boolean;
  meshDefaultApplied?: boolean;
}

const THEME_OPTIONS: Array<{ id: IslandTheme; label: string }> = [
  { id: "mesh", label: "Mesh" },
  { id: "obsidian", label: "Obsidian" },
  { id: "oled", label: "OLED" },
  { id: "frosted", label: "Frosted" },
  { id: "ghost", label: "Ghost" },
];

const ALIGN_OPTIONS: Array<{ id: IslandAlignment; label: string }> = [
  { id: "left", label: "Left" },
  { id: "center", label: "Center" },
  { id: "right", label: "Right" },
];

interface AuthPanelProps {
  spotifyConnected: boolean;
  soundcloudConnected: boolean;
  onAuthUpdated: (status: AuthStatus) => void;
  appearance: IslandAppearance;
  onAppearanceChange: (next: IslandAppearance) => void;
  onAlignChange: (align: IslandAlignment, cycleMonitor: boolean) => void;
}

export const AuthPanel: React.FC<AuthPanelProps> = ({
  spotifyConnected,
  soundcloudConnected,
  onAuthUpdated,
  appearance,
  onAppearanceChange,
  onAlignChange,
}) => {
  const [spotifyClientId, setSpotifyClientId] = useState("");
  const [soundcloudToken, setSoundcloudToken] = useState("");
  const [groqApiKey, setGroqApiKey] = useState("");
  const [hasGroqKey, setHasGroqKey] = useState(false);
  const [busy, setBusy] = useState<"spotify" | "soundcloud" | "groq" | null>(
    null
  );
  const [statusMsg, setStatusMsg] = useState<string | null>(null);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    void ipc
      .hasGroqApiKey()
      .then((ok) => setHasGroqKey(ok))
      .catch(() => {});
  }, []);

  const handleSaveGroqKey = async (clear = false) => {
    if (!isTauriRuntime()) return;
    setBusy("groq");
    try {
      const value = clear ? "" : groqApiKey.trim();
      const saved = await ipc.saveGroqApiKey(value);
      setHasGroqKey(saved);
      if (saved) setGroqApiKey("");
      setStatusMsg(
        saved
          ? "Đã lưu Groq Whisper API key vào OS keyring."
          : "Đã xóa Groq API key."
      );
    } catch (err) {
      setStatusMsg(String(err));
    } finally {
      setBusy(null);
    }
  };

  const isFrosted = appearance.theme === "frosted";
  const cardCls = isFrosted
    ? "rounded-xl bg-black/[0.05] border border-black/10 p-2.5 space-y-2"
    : "rounded-xl bg-white/[0.04] border border-white/10 p-2.5 space-y-2";
  const inputCls = isFrosted
    ? "flex-1 rounded-lg bg-white/80 border border-black/15 px-2 py-1 text-[11px] text-zinc-900 placeholder:text-zinc-500 focus:outline-none focus:border-zinc-500"
    : "flex-1 rounded-lg bg-zinc-900/90 border border-white/10 px-2 py-1 text-[11px] text-white placeholder:text-zinc-500 focus:outline-none focus:border-white/30";
  const mutedTextCls = isFrosted ? "text-zinc-600" : "text-zinc-400";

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
      className={`mt-2.5 pt-2.5 border-t h-[196px] overflow-y-auto pr-1 text-xs space-y-2 ${
        isFrosted
          ? "border-black/10 text-zinc-900"
          : "border-white/10 text-zinc-200"
      }`}
    >
      {/* Appearance & Position */}
      <div className={cardCls}>
        <div className="flex items-center justify-between">
          <span className="font-semibold text-[11px] tracking-tight">
            Appearance &amp; Position
          </span>
          <span className={`text-[10px] font-mono tabular-nums ${mutedTextCls}`}>
            {appearance.opacity}%
          </span>
        </div>

        {/* Theme Pills */}
        <div className="grid grid-cols-5 gap-1">
          {THEME_OPTIONS.map(({ id, label }) => {
            const active = appearance.theme === id;
            return (
              <motion.button
                key={id}
                type="button"
                whileTap={{ scale: SCALE.press }}
                transition={SPRING.press}
                onClick={() => onAppearanceChange({ ...appearance, theme: id })}
                className={`py-1 px-1 rounded-lg text-[9.5px] font-medium truncate transition-colors duration-150 border ${
                  active
                    ? isFrosted
                      ? "bg-zinc-900 text-white border-zinc-900"
                      : "bg-white text-black border-white"
                    : isFrosted
                      ? "bg-black/[0.04] text-zinc-700 border-black/10 hover:bg-black/10"
                      : "bg-white/[0.05] text-zinc-300 border-white/10 hover:bg-white/10"
                }`}
              >
                {label}
              </motion.button>
            );
          })}
        </div>

        {/* Glass Opacity Slider (25% - 100%) */}
        <div className="space-y-1">
          <div className="flex items-center justify-between text-[10px]">
            <span className={mutedTextCls}>Độ trong suốt nền</span>
            <span className="font-mono tabular-nums font-medium">
              {appearance.opacity}%
            </span>
          </div>
          <input
            type="range"
            min={25}
            max={100}
            step={1}
            aria-label="Glass Opacity"
            value={appearance.opacity}
            onChange={(e) =>
              onAppearanceChange({
                ...appearance,
                opacity: Number(e.target.value),
              })
            }
            className={`w-full h-1.5 cursor-pointer ${
              isFrosted ? "accent-zinc-900" : "accent-white"
            }`}
          />
        </div>

        {/* Position & Monitor Buttons */}
        <div className="grid grid-cols-4 gap-1">
          {ALIGN_OPTIONS.map(({ id, label }) => {
            const active = appearance.align === id;
            return (
              <motion.button
                key={id}
                type="button"
                whileTap={{ scale: SCALE.press }}
                transition={SPRING.press}
                onClick={() => onAlignChange(id, false)}
                className={`py-1 px-1 rounded-lg text-[9.5px] font-medium truncate transition-colors duration-150 border ${
                  active
                    ? isFrosted
                      ? "bg-zinc-900 text-white border-zinc-900"
                      : "bg-white text-black border-white"
                    : isFrosted
                      ? "bg-black/[0.04] text-zinc-700 border-black/10 hover:bg-black/10"
                      : "bg-white/[0.05] text-zinc-300 border-white/10 hover:bg-white/10"
                }`}
              >
                {label}
              </motion.button>
            );
          })}
          <motion.button
            type="button"
            whileTap={{ scale: SCALE.press }}
            transition={SPRING.press}
            onClick={() => onAlignChange(appearance.align, true)}
            title="Move island to next monitor"
            className={`py-1 px-1 rounded-lg text-[9.5px] font-medium transition-colors duration-150 border truncate ${
              isFrosted
                ? "bg-black/[0.04] text-zinc-700 border-black/10 hover:bg-black/10"
                : "bg-white/[0.05] text-zinc-300 border-white/10 hover:bg-white/10"
            }`}
          >
            Next Mon
          </motion.button>
        </div>

        {/* Click-Through Mode Toggle (click tabs behind Dynamic Island; hold Alt to interact) */}
        <motion.button
          type="button"
          whileTap={{ scale: SCALE.press }}
          transition={SPRING.press}
          onClick={() => {
            const next = !appearance.clickThrough;
            onAppearanceChange({ ...appearance, clickThrough: next });
            if (isTauriRuntime()) {
              void ipc.setClickThroughMode(next).catch(() => {});
            }
          }}
          className={`w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg text-[10px] font-medium border transition-colors ${
            appearance.clickThrough
              ? isFrosted
                ? "bg-zinc-900 text-white border-zinc-900"
                : "bg-white text-black border-white"
              : isFrosted
                ? "bg-black/[0.04] text-zinc-700 border-black/10 hover:bg-black/10"
                : "bg-white/[0.05] text-zinc-300 border-white/10 hover:bg-white/10"
          }`}
        >
          <span>Xuyên chuột tab sau (Ctrl+Shift+G / giữ Alt)</span>
          <span className="font-mono font-semibold">
            {appearance.clickThrough ? "ON" : "OFF"}
          </span>
        </motion.button>
      </div>

      {/* Groq Whisper AI Lyrics (Free) */}
      <div className={cardCls}>
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-1.5 font-medium text-[11px]">
            <span>✨</span>
            <span>Groq Whisper AI Lyrics</span>
          </div>
          {hasGroqKey ? (
            <div className="flex items-center gap-2">
              <span className="text-[10px] text-emerald-500 font-medium">
                Ready
              </span>
              <button
                type="button"
                onClick={() => void handleSaveGroqKey(true)}
                disabled={busy !== null}
                className="text-[10px] text-rose-400 hover:text-rose-300"
              >
                Clear
              </button>
            </div>
          ) : (
            <span className={`text-[10px] ${mutedTextCls}`}>
              Free • console.groq.com
            </span>
          )}
        </div>
        <div className="flex gap-1.5">
          <input
            type="password"
            value={groqApiKey}
            onChange={(e) => setGroqApiKey(e.target.value)}
            placeholder={
              hasGroqKey
                ? "Đã lưu key (nhập key mới để đổi)"
                : "Dán Groq API key (gsk_...)"
            }
            className={inputCls}
          />
          <button
            type="button"
            onClick={() => void handleSaveGroqKey(false)}
            disabled={busy !== null || !groqApiKey.trim()}
            className="px-2.5 py-1 rounded-lg bg-amber-400 text-black font-semibold text-[11px] hover:brightness-110 transition disabled:opacity-40"
          >
            {busy === "groq" ? "..." : "Save"}
          </button>
        </div>
      </div>

      {/* Spotify PKCE */}
      <div className={cardCls}>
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
            <span className={`text-[10px] ${mutedTextCls}`}>Not connected</span>
          )}
        </div>
        {!spotifyConnected && (
          <div className="flex gap-1.5">
            <input
              type="text"
              value={spotifyClientId}
              onChange={(e) => setSpotifyClientId(e.target.value)}
              placeholder="Spotify App Client ID"
              className={inputCls}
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
      <div className={cardCls}>
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-1.5 font-medium text-[11px]">
            <SoundCloudIcon className="w-3.5 h-3.5 text-soundcloud" />
            <span>SoundCloud</span>
          </div>
          {soundcloudConnected ? (
            <span className="text-[10px] text-emerald-500 font-medium">Ready</span>
          ) : (
            <span className={`text-[10px] ${mutedTextCls}`}>Auto or OAuth</span>
          )}
        </div>
        <div className="flex gap-1.5">
          <input
            type="password"
            value={soundcloudToken}
            onChange={(e) => setSoundcloudToken(e.target.value)}
            placeholder="Optional oauth_token (for personal playlists)"
            className={inputCls}
          />
          <button
            onClick={handleConnectSoundCloud}
            disabled={busy !== null}
            className="px-2.5 py-1 rounded-lg bg-soundcloud text-white font-semibold text-[11px] hover:brightness-110 transition disabled:opacity-40"
          >
            {busy === "soundcloud" ? "..." : "Save"}
          </button>
        </div>
      </div>

      {statusMsg && (
        <p className={`text-[10px] truncate ${mutedTextCls}`} title={statusMsg}>
          {statusMsg}
        </p>
      )}
    </motion.div>
  );
};
