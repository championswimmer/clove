import { useEffect, useState } from "react";

/** `on`, but only once it has stayed on for `ms`: loads that finish fast never flash a loading state. */
export function useDelayed(on: boolean, ms = 150): boolean {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    if (!on) {
      setShown(false);
      return;
    }
    const t = setTimeout(() => setShown(true), ms);
    return () => clearTimeout(t);
  }, [on, ms]);
  return on && shown;
}

/** Seconds since `on` became true, ticking while it stays on; 0 when off. */
export function useElapsed(on: boolean): number {
  const [secs, setSecs] = useState(0);
  useEffect(() => {
    setSecs(0);
    if (!on) return;
    const start = Date.now();
    const t = setInterval(() => setSecs((Date.now() - start) / 1000), 250);
    return () => clearInterval(t);
  }, [on]);
  return secs;
}

/** " · 2.4s" once a wait passes a second, so a long one shows it is still going. */
export const elapsedLabel = (secs: number) => (secs >= 1 ? ` · ${secs.toFixed(1)}s` : "");
