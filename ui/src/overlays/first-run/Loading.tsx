// The loading page: the mirage loader (brand/Loader.tsx) until Studio has something true to show,
// then `children` (the app). The steps follow real events: 1 until the draft arrives (`ready`), 2
// while the first figures are on their way. In live and admin mode that is the live stream's hello;
// there is no batch run to wait for. In batch mode step 3 shows while the first run runs, and it
// ends when that run settles, finished or
// blocked (no `traffic:`, a draft that does not build, a failed run): the app then shows the reason
// itself. A first run still going after FIRST_RUN_CAP_MS opens the app anyway, so it never loops
// forever. A draft that cannot be loaded shows the reason inline with a Retry.

import { useEffect, useState, type ReactNode } from "react";
import { Loader, type LoaderStep } from "../../look/brand/Loader";
import { getMinLoadMs, markVisited } from "../../settings";
import { useDraft } from "../../data/store/draft";
import { useLive } from "../../data/store/live";
import { isLive, useMode } from "../../data/store/mode";
import { useRun } from "../../data/store/run";
import { usePrefersReducedMotion } from "./motion";
import { QUOTES } from "./quotes";

export const FIRST_RUN_CAP_MS = 15000;
/** Step 1 waits this long for the draft before it says the server is not answering. */
export const DRAFT_STALL_MS = 10000;
const STALL_REASON = "kaanal has not answered for 10 s. Is it still running?";

export function Loading({
  ready,
  children,
  quotes = QUOTES,
  random = Math.random,
  minMs = getMinLoadMs(),
}: {
  /** The draft has loaded. */
  ready: boolean;
  children: ReactNode;
  quotes?: string[];
  /** Where the quotes come from; a test passes a fixed one. */
  random?: () => number;
  /** The loader stays at least this long (a setting, 2.5 s by default) so it is seen, not flashed. */
  minMs?: number;
}) {
  const error = useDraft((s) => s.error);
  const load = useDraft((s) => s.load);
  const status = useRun((s) => s.status);
  const ran = useRun((s) => s.latest !== null || s.status === "done" || s.status === "blocked");
  const live = useMode((s) => isLive(s.mode));
  const streaming = useLive((s) => s.hello !== null);
  const settled = live ? streaming : ran;
  const [capped, setCapped] = useState(false);
  const [minElapsed, setMinElapsed] = useState(false);
  const still = usePrefersReducedMotion();
  // no hold for reduced motion (a still picture gains nothing from waiting) or a hidden tab
  const hold = still || document.hidden ? 0 : minMs;
  const [revealed, setRevealed] = useState(false);
  const [stalled, setStalled] = useState(false);
  /** A Retry in flight: back to step 1, and a second click cannot start a parallel load. */
  const [retrying, setRetrying] = useState(false);

  useEffect(() => {
    if (hold <= 0) return;
    const t = setTimeout(() => setMinElapsed(true), hold);
    return () => clearTimeout(t);
  }, [hold]);

  useEffect(() => {
    if (!ready) return;
    const t = setTimeout(() => setCapped(true), FIRST_RUN_CAP_MS);
    return () => clearTimeout(t);
  }, [ready]);

  // `getDraft` has no timeout: a server that accepts the connection and never answers is named
  useEffect(() => {
    if (ready || (error && !retrying)) return;
    const t = setTimeout(() => setStalled(true), DRAFT_STALL_MS);
    return () => clearTimeout(t);
  }, [ready, error, retrying]);

  const retry = () => {
    setRetrying(true);
    setStalled(false);
    void load().finally(() => setRetrying(false));
  };

  if (revealed) return <>{children}</>;
  const step: LoaderStep = !ready
    ? stalled || (error && !retrying)
      ? "failed"
      : 1
    : settled || capped
      ? hold > 0 && !minElapsed
        ? 3 // all done early: stay on the last true step until the hold ends
        : "ready"
      : status === "running"
        ? 3
        : 2;
  return (
    <Loader
      step={step}
      reason={stalled ? STALL_REASON : (error ?? undefined)}
      onDone={() => {
        markVisited();
        setRevealed(true);
      }}
      onRetry={retry}
      quotes={quotes}
      random={random}
    />
  );
}
