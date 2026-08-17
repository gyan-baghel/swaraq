import { useCallback, useEffect, useRef, useState } from "react";
import { load } from "@tauri-apps/plugin-store";
import type { AppSettings, HistoryEntry } from "../types";

const STORE_PATH = "history.json";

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
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;

  useEffect(() => {
    let active = true;
    load(STORE_PATH, { defaults: { entries: [] }, autoSave: 150 })
      .then((store) => store.get<HistoryEntry[]>("entries"))
      .then((saved) => {
        if (!active || !Array.isArray(saved)) return;
        const clean = pruneHistory(
          saved.filter(
            (entry) =>
              entry &&
              typeof entry.text === "string" &&
              typeof entry.createdAt === "string",
          ),
          settingsRef.current.historyRetentionDays,
        );
        setEntries(clean);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, []);

  const persist = useCallback((next: HistoryEntry[]) => {
    setEntries(next);
    void load(STORE_PATH, { defaults: { entries: [] }, autoSave: 150 })
      .then((store) => store.set("entries", next))
      .catch(() => undefined);
  }, []);

  const add = useCallback((text: string) => {
    const current = settingsRef.current;
    if (!current.historyEnabled || !text.trim()) return;
    setEntries((existing) => {
      const next = pruneHistory(
        [
          {
            id: crypto.randomUUID(),
            text,
            createdAt: new Date().toISOString(),
            modelId: current.model,
            language: current.language,
          },
          ...existing,
        ],
        current.historyRetentionDays,
      );
      void load(STORE_PATH, { defaults: { entries: [] }, autoSave: 150 })
        .then((store) => store.set("entries", next))
        .catch(() => undefined);
      return next;
    });
  }, []);

  // Updates functionally rather than through `persist` so the callback can stay
  // stable without closing over a stale `entries`, exactly as `add` does.
  const remove = useCallback((id: string) => {
    setEntries((existing) => {
      const next = existing.filter((entry) => entry.id !== id);
      void load(STORE_PATH, { defaults: { entries: [] }, autoSave: 150 })
        .then((store) => store.set("entries", next))
        .catch(() => undefined);
      return next;
    });
  }, []);

  const clear = useCallback(() => persist([]), [persist]);
  return { entries, add, remove, clear };
}
