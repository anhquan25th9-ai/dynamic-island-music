import type { SoundCloudAudioStream } from "../types/ipc";

function base64ToUint8Array(b64: string): Uint8Array<ArrayBuffer> {
  const binary = atob(b64);
  const len = binary.length;
  const buffer = new ArrayBuffer(len);
  const bytes = new Uint8Array(buffer);
  for (let i = 0; i < len; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

export interface WebAudioCallbacks {
  onTimeUpdate?: (positionMs: number, durationMs?: number) => void;
  onPlayingChange?: (isPlaying: boolean) => void;
  onEnded?: () => void;
  onError?: (message: string) => void;
}

/**
 * Native Chromium WebView2 audio engine for SoundCloud streams.
 * Uses MediaSource Extensions (MSE) for SoundCloud fMP4/AAC (`audio/mp4; codecs="mp4a.40.2"`)
 * and Blob URLs for progressive MP3 streams — guaranteeing hardware-decoded playback,
 * accurate seeking, smooth volume control, and zero codec crashes.
 */
class WebAudioPlayer {
  private audio: HTMLAudioElement;
  private currentUrl: string | null = null;
  private loadSeq = 0;
  private callbacks: WebAudioCallbacks = {};

  constructor() {
    this.audio = new Audio();
    this.audio.preload = "auto";
    this.audio.volume = 0.8;

    this.audio.addEventListener("timeupdate", () => {
      const posMs = Math.floor(this.audio.currentTime * 1000);
      const durMs = Number.isFinite(this.audio.duration)
        ? Math.floor(this.audio.duration * 1000)
        : undefined;
      this.callbacks.onTimeUpdate?.(posMs, durMs);
    });

    this.audio.addEventListener("play", () => {
      this.callbacks.onPlayingChange?.(true);
    });

    this.audio.addEventListener("pause", () => {
      this.callbacks.onPlayingChange?.(false);
    });

    this.audio.addEventListener("ended", () => {
      this.callbacks.onPlayingChange?.(false);
      this.callbacks.onEnded?.();
    });

    this.audio.addEventListener("error", () => {
      const code = this.audio.error?.code ?? 0;
      this.callbacks.onError?.(`Audio playback error (code ${code})`);
    });
  }

  setCallbacks(cb: WebAudioCallbacks) {
    this.callbacks = cb;
  }

  private cleanupUrl() {
    if (this.currentUrl) {
      URL.revokeObjectURL(this.currentUrl);
      this.currentUrl = null;
    }
  }

  async loadAndPlay(stream: SoundCloudAudioStream): Promise<void> {
    const seq = ++this.loadSeq;
    this.audio.pause();
    this.cleanupUrl();

    const segments = stream.segments_b64.map(base64ToUint8Array);
    if (segments.length === 0) {
      throw new Error("Empty audio stream received");
    }

    const mseMime = stream.mime_type.includes("mp4")
      ? 'audio/mp4; codecs="mp4a.40.2"'
      : stream.mime_type;

    const canUseMse =
      stream.is_mse_fmp4 &&
      typeof window !== "undefined" &&
      "MediaSource" in window &&
      MediaSource.isTypeSupported(mseMime);

    if (canUseMse) {
      await new Promise<void>((resolve, reject) => {
        const ms = new MediaSource();
        const url = URL.createObjectURL(ms);
        this.currentUrl = url;
        this.audio.src = url;

        ms.addEventListener(
          "sourceopen",
          () => {
            if (seq !== this.loadSeq) {
              resolve();
              return;
            }
            try {
              const sb = ms.addSourceBuffer(mseMime);
              let idx = 0;
              let started = false;

              const appendNext = () => {
                if (seq !== this.loadSeq) return;
                if (idx >= segments.length) {
                  if (ms.readyState === "open" && !sb.updating) {
                    try {
                      ms.endOfStream();
                    } catch {
                      // ignore endOfStream race
                    }
                  }
                  if (!started) {
                    started = true;
                    void this.audio
                      .play()
                      .then(resolve)
                      .catch((e) => reject(e));
                  }
                  return;
                }
                const chunk = segments[idx++];
                try {
                  sb.appendBuffer(chunk);
                } catch (err) {
                  reject(err);
                }
              };

              sb.addEventListener("updateend", () => {
                // Start playback as soon as init.mp4 + first media segment are buffered!
                if (!started && idx >= Math.min(2, segments.length)) {
                  started = true;
                  void this.audio
                    .play()
                    .then(resolve)
                    .catch((e) => reject(e));
                }
                appendNext();
              });

              sb.addEventListener("error", () => {
                reject(new Error("MediaSource buffer decode error"));
              });

              appendNext();
            } catch (err) {
              reject(err);
            }
          },
          { once: true }
        );
      });
      return;
    }

    // Progressive MP3 or non-MSE fallback: single Blob URL
    const blobType = stream.mime_type.includes("mp4")
      ? "audio/mp4"
      : "audio/mpeg";
    const blob = new Blob(segments, { type: blobType });
    const url = URL.createObjectURL(blob);
    this.currentUrl = url;
    this.audio.src = url;
    await this.audio.play();
  }

  async togglePlay(): Promise<boolean> {
    if (!this.audio.src) return false;
    if (this.audio.paused) {
      await this.audio.play();
      return true;
    } else {
      this.audio.pause();
      return false;
    }
  }

  pause() {
    this.audio.pause();
  }

  seek(positionMs: number) {
    if (!this.audio.src) return;
    const targetSec = Math.max(0, positionMs / 1000);
    if (Number.isFinite(this.audio.duration)) {
      this.audio.currentTime = Math.min(targetSec, this.audio.duration);
    } else {
      this.audio.currentTime = targetSec;
    }
  }

  setVolume(volumePercent: number) {
    this.audio.volume = Math.min(1, Math.max(0, volumePercent / 100));
  }

  hasAudioLoaded(): boolean {
    return Boolean(this.audio.src);
  }
}

export const webAudioPlayer = new WebAudioPlayer();
