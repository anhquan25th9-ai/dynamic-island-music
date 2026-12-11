import type { Transition } from "framer-motion";

/**
 * Motion tokens derived directly from Animate UI's token specification
 * (spring.morph, spring.press, spring.selection, spring.checkPop, spring.progress,
 *  transition.swap, transition.panelIn / panelOut, scale, and blur).
 */
export const EASE = {
  out: [0.23, 1, 0.32, 1] as const,
  soft: [0.215, 0.61, 0.355, 1] as const,
  leave: [0, 0, 0.58, 1] as const,
  enter: [0.25, 0.1, 0.35, 1] as const,
  color: [0.25, 0.1, 0.25, 1] as const,
};

export const SPRING = {
  morph: {
    type: "spring",
    stiffness: 660,
    damping: 52,
  } satisfies Transition,
  press: {
    type: "spring",
    stiffness: 550,
    damping: 30,
    restSpeed: 10,
  } satisfies Transition,
  selection: {
    type: "spring",
    stiffness: 300,
    damping: 30,
  } satisfies Transition,
  checkPop: {
    type: "spring",
    stiffness: 500,
    damping: 24,
  } satisfies Transition,
  progress: {
    type: "spring",
    stiffness: 300,
    damping: 35,
    restDelta: 0.01,
    restSpeed: 0.1,
  } satisfies Transition,
};

export const TRANSITION = {
  swap: { duration: 0.15, ease: EASE.out } satisfies Transition,
  panelIn: { duration: 0.26, ease: EASE.enter } satisfies Transition,
  panelOut: { duration: 0.14, ease: EASE.leave } satisfies Transition,
  fade: { duration: 0.18, ease: EASE.out } satisfies Transition,
};

export const SCALE = {
  press: 0.97,
  choice: 0.985,
  icon: 0.5,
};

export const BLUR = {
  icon: "blur(2px)",
  panel: "blur(5px)",
  none: "blur(0px)",
};
