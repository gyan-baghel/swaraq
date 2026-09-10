import { useEffect } from "react";

/** Development-only counters: names are static, never transcript/settings data. */
export type DiagnosticMetric =
  | "render.hud"
  | "render.home"
  | "render.history"
  | "render.settings"
  | "event.audio"
  | "event.hud"
  | "event.main"
  | "storage.settings"
  | "storage.history";

type TimingMetric = "session.start" | "session.stop" | "insertion";

export function createDiagnostics(enabled: boolean) {
  const counters: Partial<Record<DiagnosticMetric, number>> = {};
  const count = (metric: DiagnosticMetric) => {
    if (enabled) counters[metric] = (counters[metric] ?? 0) + 1;
  };
  return {
    count,
    snapshot: () => ({ ...counters }),
    async measure<T>(
      metric: TimingMetric | "storage.settings" | "storage.history",
      operation: () => Promise<T>,
    ): Promise<T> {
      if (!enabled) return operation();
      if (metric.startsWith("storage.")) count(metric as DiagnosticMetric);
      const start = performance.now();
      let ok = false;
      try {
        const value = await operation();
        ok = true;
        return value;
      } finally {
        console.debug("swaraq-diagnostics", {
          metric,
          elapsedMs: performance.now() - start,
          ok,
        });
      }
    },
  };
}

const enabled =
  import.meta.env.DEV && import.meta.env.VITE_SWARAQ_DIAGNOSTICS === "1";
export const diagnostics = createDiagnostics(enabled);

// One bounded counter map per webview. No per-audio-event console output.
if (enabled) {
  const timer = window.setInterval(() => {
    console.debug("swaraq-diagnostics", {
      metric: "counters",
      counters: diagnostics.snapshot(),
    });
  }, 5000);
  import.meta.hot?.dispose(() => window.clearInterval(timer));
}

/** Counts committed effects, including StrictMode's development replay. */
export function useDiagnosticRender(metric: DiagnosticMetric) {
  useEffect(() => diagnostics.count(metric));
}
