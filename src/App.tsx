import React from "react";
import { MotionConfig } from "framer-motion";
import { DynamicIsland } from "./components/DynamicIsland";
import { isTauriRuntime } from "./types/ipc";

export const App: React.FC = () => {
  const isBrowserDemo = !isTauriRuntime();

  return (
    <MotionConfig reducedMotion="user">
      <main
        className={`w-screen h-screen overflow-hidden relative ${
          isBrowserDemo
            ? "bg-[radial-gradient(ellipse_at_top,_#1e1b4b_0%,_#09090b_55%,_#030712_100%)]"
            : "bg-transparent"
        }`}
      >
        <DynamicIsland />

        {isBrowserDemo && (
          <div className="pointer-events-none fixed bottom-8 inset-x-0 flex flex-col items-center text-center px-6">
            <div className="rounded-2xl bg-white/[0.04] border border-white/10 backdrop-blur-md px-5 py-3 text-xs text-zinc-300 space-y-1 max-w-md">
              <p className="font-semibold text-white">
                Dynamic Island Music — Interactive UI Preview
              </p>
              <p className="text-zinc-400">
                Hover over the top pill to expand • Click the Spotify/SoundCloud badge to switch sources • Click the Sync icon to open the Cross-Platform Sync Drawer.
              </p>
            </div>
          </div>
        )}
      </main>
    </MotionConfig>
  );
};

export default App;
