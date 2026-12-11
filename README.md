# Dynamic Island Desktop Music Player (Spotify + SoundCloud Sync)

A lightweight native Windows desktop overlay built with **Rust**, **Tauri v2**, **React + TypeScript**, **TailwindCSS**, **Framer Motion**, and **SQLite (`rusqlite`)**.

## Architecture

- **Agent 1 — Tauri Core & Window Physics (`src-tauri/src/window.rs`, `shortcuts.rs`, `ipc.rs`)**
  - Frameless, transparent, always-on-top, taskbar-hidden overlay centered at the top edge of the active monitor (multi-monitor & DPI-aware).
  - Dynamic Windows click-through (`set_ignore_cursor_events`) driven by a low-CPU Rust cursor hit-tester synced to the live DOM pill bounds.
  - Global hardware Media Key shortcuts (`MediaPlayPause`, `MediaTrackNext`, `MediaTrackPrevious`).
- **Agent 2 — Unified Music Engine (`src-tauri/src/providers/`, `player.rs`)**
  - Unified `MusicProvider` trait abstracting Spotify & SoundCloud behind a single command set.
  - **Spotify:** Desktop OAuth2 PKCE flow with ephemeral localhost callback (`127.0.0.1:28471`, closed immediately after token exchange), automatic token refresh, OS `keyring` storage, and Spotify Connect playback control.
  - **SoundCloud:** Async v2 client with automatic public `client_id` extraction from the SoundCloud web player, optional OAuth token support, and low-latency native Rust audio playback via `rodio` + `symphonia`.
- **Agent 3 — Cross-Platform Sync Engine (`src-tauri/src/sync/`)**
  - Track normalization (strips `(Official Video)`, `[Lyrics]`, `feat.`, etc.), ISRC exact matching, Jaro-Winkler fuzzy matching (`strsim`), and `< 3s` duration tolerance check.
  - Async `tokio::sync::mpsc` worker queue + SQLite mapping cache (`sync_cache.db`) to prevent duplicate syncs, emitting real-time `sync_progress` events.
- **Agent 4 — Dynamic Island UI (`src/components/`)**
  - 60/120fps Framer Motion spring physics across **Compact** (`220×36`), **Expanded** (`420×160`), and **Sync / Auth Drawer** (`420×380`).
  - Dominant album-art color extraction for soft ambient border glow.

## Building the Standalone Windows `.exe` / Installer

Prerequisites on Windows:
1. **Rust toolchain** (`rustup` / `cargo`)
2. **Visual Studio 2022 C++ Build Tools** (Desktop development with C++ workload)
3. **Node.js** (already installed) & **Microsoft Edge WebView2** (already installed)

Run:
```powershell
.\scripts\build-windows.ps1
```

Output binaries in `src-tauri/target/release/`:
- Portable executable: `src-tauri/target/release/dynamic-island-music.exe`
- NSIS installer: `src-tauri/target/release/bundle/nsis/`
- MSI installer: `src-tauri/target/release/bundle/msi/`
