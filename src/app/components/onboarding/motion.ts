import { flushSync } from "react-dom";

/** Which way setup is moving. Back plays the step change in reverse; finish
 *  hands the window over to the app. */
export type StepDirection = "forward" | "back" | "finish";

type ViewTransitionDocument = Document & {
  startViewTransition?: (update: () => void) => { finished: Promise<void> };
};

const viewTransitionsSupported = () =>
  typeof document !== "undefined" &&
  typeof (document as ViewTransitionDocument).startViewTransition ===
    "function";

export const prefersReducedMotion = () =>
  typeof window !== "undefined" &&
  window.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true;

// The step stage has its own enter animation for webviews without view
// transitions. Where they exist the transition owns the step change, so the
// fallback is switched off once, up front, and never toggled mid-flow (toggling
// `animation` back on would replay it).
if (viewTransitionsSupported()) {
  document.documentElement.dataset.onboardingVt = "";
}

/**
 * Apply a setup step change. With view transitions the outgoing step slides
 * away while the incoming one settles in, and the header and footer hold still.
 * Reduced motion, or a webview without the API, applies the change at once.
 */
export function changeOnboardingStep(
  update: () => void,
  direction: StepDirection = "forward",
) {
  if (!viewTransitionsSupported() || prefersReducedMotion()) {
    update();
    return;
  }
  const root = document.documentElement;
  root.dataset.onboardingDirection = direction;
  const transition = (document as ViewTransitionDocument).startViewTransition!(
    () => flushSync(update),
  );
  void transition.finished
    .catch(() => undefined)
    .finally(() => {
      if (root.dataset.onboardingDirection === direction) {
        delete root.dataset.onboardingDirection;
      }
    });
}
