import { useCallback, useRef } from "react";
import type { AppSettings, HistoryEntry } from "../types";
import {
  historyTransport,
  historyUpsert,
  historyDelete,
  historyRetry,
} from "../services/history";
import { useStorage } from "./useStorage";

/** Legacy baseline helper; runtime retention is owned by Rust. */
export function pruneHistory(
  entries: HistoryEntry[],
  retention: AppSettings["historyRetentionDays"],
  now = Date.now(),
) {
  if (retention === null) return entries;
  const cutoff = now - retention * 86_400_000;
  return entries.filter((entry) => Date.parse(entry.createdAt) >= cutoff);
}

export function useHistory(settings: AppSettings) {
  const state = useStorage(historyTransport, []);
  const { perform, snapshot } = state;
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const add = useCallback(
    async (
      text: string,
      sessionId: string = crypto.randomUUID(),
      selected = settingsRef.current,
      outcome: HistoryEntry["outcome"] = null,
    ) => {
      const result = await perform(() =>
        historyUpsert({
          id: sessionId,
          text,
          createdAt: new Date().toISOString(),
          modelId: selected.model,
          language: selected.language,
          outcome,
        }),
      );
      if (!result)
        throw new Error(
          "History command failed; the transcript remains available",
        );
      if (result.status === "not-requested") return "not-requested" as const;
      if (!result.ready || result.persistence !== "saved")
        throw new Error(result.error?.message ?? "History is not saved");
      return "saved" as const;
    },
    [perform],
  );
  const remove = useCallback(
    (id: string) => {
      void perform(() => historyDelete(id));
    },
    [perform],
  );
  const clear = useCallback(() => {
    void perform(() => historyDelete(null));
  }, [perform]);
  const retry = async () => {
    if (!snapshot.ready && !snapshot.error) {
      state.reconnect();
      return;
    }
    await perform(() => historyRetry(snapshot.ready ? "save" : "load"));
  };
  return {
    entries: snapshot.value,
    ready: snapshot.ready,
    error: state.error,
    snapshot,
    add,
    remove,
    clear,
    retry,
  };
}
