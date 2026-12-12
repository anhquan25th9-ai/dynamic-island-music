import React, { useEffect, useRef, useState } from "react";
import { motion } from "framer-motion";
import { webAudioPlayer } from "../utils/webAudioPlayer";

interface AudioVisualizerProps {
  isPlaying: boolean;
  accentRgb: string;
}

const BARS = [
  { delay: 0, peaks: [0.35, 0.95, 0.45, 0.8, 0.35] },
  { delay: 0.14, peaks: [0.6, 0.35, 1.0, 0.5, 0.6] },
  { delay: 0.28, peaks: [0.45, 0.85, 0.3, 0.9, 0.45] },
  { delay: 0.08, peaks: [0.7, 0.4, 0.85, 0.35, 0.7] },
];

export const AudioVisualizer: React.FC<AudioVisualizerProps> = ({
  isPlaying,
  accentRgb,
}) => {
  const [hasLiveFft, setHasLiveFft] = useState(false);
  const barRefs = useRef<Array<HTMLSpanElement | null>>([]);
  const liveRef = useRef(false);
  const nullFramesRef = useRef(0);

  useEffect(() => {
    if (!isPlaying) {
      liveRef.current = false;
      nullFramesRef.current = 0;
      setHasLiveFft(false);
      return;
    }

    let rafId = 0;
    const tick = () => {
      const bands = webAudioPlayer.getFrequencyBands(BARS.length);
      if (bands) {
        nullFramesRef.current = 0;
        if (!liveRef.current) {
          liveRef.current = true;
          setHasLiveFft(true);
        }
        for (let i = 0; i < BARS.length; i++) {
          const el = barRefs.current[i];
          if (el) {
            const px = Math.max(3, Math.round(bands[i] * 14));
            el.style.height = `${px}px`;
          }
        }
      } else {
        nullFramesRef.current += 1;
        // Brief hysteresis (~15 frames / 250ms) so quiet beats don't flicker back to animated fallback
        if (liveRef.current && nullFramesRef.current > 15) {
          liveRef.current = false;
          setHasLiveFft(false);
        }
      }
      rafId = window.requestAnimationFrame(tick);
    };

    rafId = window.requestAnimationFrame(tick);
    return () => {
      window.cancelAnimationFrame(rafId);
    };
  }, [isPlaying]);

  if (isPlaying && hasLiveFft) {
    return (
      <div className="flex items-end gap-[2.5px] h-3.5 w-4 shrink-0">
        {BARS.map((_, idx) => (
          <span
            key={idx}
            ref={(el) => {
              barRefs.current[idx] = el;
            }}
            className="w-[2.5px] rounded-full transition-[height] duration-75"
            style={{
              height: "4px",
              backgroundColor: `rgb(${accentRgb})`,
            }}
          />
        ))}
      </div>
    );
  }

  return (
    <div className="flex items-end gap-[2.5px] h-3.5 w-4 shrink-0">
      {BARS.map((bar, idx) => (
        <motion.span
          key={idx}
          className="w-[2.5px] rounded-full"
          style={{ backgroundColor: `rgb(${accentRgb})` }}
          animate={
            isPlaying
              ? { height: bar.peaks.map((p) => `${Math.round(p * 14)}px`) }
              : { height: "3px" }
          }
          transition={
            isPlaying
              ? {
                  duration: 0.95,
                  repeat: Infinity,
                  ease: "easeInOut",
                  delay: bar.delay,
                }
              : { duration: 0.25 }
          }
        />
      ))}
    </div>
  );
};
