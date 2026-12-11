export function makeAlbumArt(
  c1: string,
  c2: string,
  c3: string,
  accent: string,
  label: string
): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
    <defs>
      <linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="${c1}"/>
        <stop offset="55%" stop-color="${c2}"/>
        <stop offset="100%" stop-color="${c3}"/>
      </linearGradient>
      <radialGradient id="glow" cx="35%" cy="30%" r="65%">
        <stop offset="0%" stop-color="${accent}" stop-opacity="0.75"/>
        <stop offset="100%" stop-color="${c3}" stop-opacity="0"/>
      </radialGradient>
    </defs>
    <rect width="240" height="240" rx="28" fill="url(#bg)"/>
    <rect width="240" height="240" rx="28" fill="url(#glow)"/>
    <circle cx="120" cy="112" r="64" fill="rgba(9,9,11,0.58)" stroke="rgba(255,255,255,0.18)" stroke-width="2"/>
    <circle cx="120" cy="112" r="46" fill="none" stroke="rgba(255,255,255,0.12)" stroke-width="1.5"/>
    <circle cx="120" cy="112" r="24" fill="${accent}"/>
    <circle cx="120" cy="112" r="7" fill="#09090b"/>
    <text x="120" y="210" text-anchor="middle" fill="rgba(255,255,255,0.88)" font-family="Segoe UI, sans-serif" font-size="16" font-weight="700" letter-spacing="2">${label}</text>
  </svg>`;
  return "data:image/svg+xml;utf8," + encodeURIComponent(svg);
}

export const ART_BLINDING = makeAlbumArt(
  "#1DB954",
  "#0f766e",
  "#09090b",
  "#34d399",
  "AFTER HOURS"
);

export const ART_MIDNIGHT = makeAlbumArt(
  "#6366f1",
  "#312e81",
  "#09090b",
  "#a855f7",
  "MIDNIGHT"
);

export const ART_NIGHTCALL = makeAlbumArt(
  "#FF5500",
  "#be123c",
  "#09090b",
  "#fb923c",
  "NIGHTCALL"
);

export const ART_LOFI = makeAlbumArt(
  "#f59e0b",
  "#9a3412",
  "#09090b",
  "#fcd34d",
  "LOFI BEATS"
);
