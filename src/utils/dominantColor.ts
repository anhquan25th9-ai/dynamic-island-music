import type { MusicSource } from "../types/ipc";

const FALLBACK_COLORS: Record<MusicSource, string> = {
  spotify: "29, 185, 84",
  soundcloud: "255, 85, 0",
};

/**
 * Extracts a vibrant dominant RGB color from an album cover URL using an offscreen canvas.
 * Falls back smoothly to the active music source's brand accent if CORS or decoding fails.
 */
export async function extractDominantColor(
  imageUrl: string | null,
  source: MusicSource
): Promise<string> {
  const fallback = FALLBACK_COLORS[source];
  if (!imageUrl) return fallback;

  return new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = "anonymous";

    const timeout = window.setTimeout(() => resolve(fallback), 1500);

    img.onload = () => {
      window.clearTimeout(timeout);
      try {
        const canvas = document.createElement("canvas");
        const size = 24;
        canvas.width = size;
        canvas.height = size;
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        if (!ctx) {
          resolve(fallback);
          return;
        }
        ctx.drawImage(img, 0, 0, size, size);
        const { data } = ctx.getImageData(0, 0, size, size);

        let rSum = 0;
        let gSum = 0;
        let bSum = 0;
        let weightSum = 0;

        for (let i = 0; i < data.length; i += 4) {
          const r = data[i];
          const g = data[i + 1];
          const b = data[i + 2];
          const a = data[i + 3];
          if (a < 128) continue;

          // Favor saturated, mid-to-bright pixels for an appealing ambient glow
          const max = Math.max(r, g, b);
          const min = Math.min(r, g, b);
          const saturation = max === 0 ? 0 : (max - min) / max;
          const luminance = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
          if (luminance < 0.12 || luminance > 0.92) continue;

          const weight = 0.25 + saturation * 2.0;
          rSum += r * weight;
          gSum += g * weight;
          bSum += b * weight;
          weightSum += weight;
        }

        if (weightSum <= 0) {
          resolve(fallback);
          return;
        }

        const r = Math.round(rSum / weightSum);
        const g = Math.round(gSum / weightSum);
        const b = Math.round(bSum / weightSum);
        resolve(`${r}, ${g}, ${b}`);
      } catch {
        resolve(fallback);
      }
    };

    img.onerror = () => {
      window.clearTimeout(timeout);
      resolve(fallback);
    };

    img.src = imageUrl;
  });
}
