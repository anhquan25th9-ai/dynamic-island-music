import React from "react";
import { motion } from "framer-motion";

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
