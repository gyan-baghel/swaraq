import { diagnostics } from "../lib/diagnostics";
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
  const [error, setError] = useState<string | null>(null);
  const entriesRef = useRef<HistoryEntry[]>([]);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const initialized = useRef<Promise<void>>(Promise.resolve());
  const mounted = useRef(true);
  const publish = useCallback((next: HistoryEntry[]) => {
    entriesRef.current = next;
    if (mounted.current) setEntries(next);
  }, []);

  useEffect(() => {
    mounted.current = true;
    let active = true;
    initialized.current = load(STORE_PATH, {
      defaults: { entries: [] },
      autoSave: false,
    })
      .then((store) => store.get<HistoryEntry[]>("entries"))
      .then((saved) => {
        if (!active) return;
        if (saved !== undefined && !Array.isArray(saved))
          throw new Error("History could not be read");
        publish(
          pruneHistory(
            (saved ?? []).filter(
              (entry) =>
                entry &&
                typeof entry.text === "string" &&
                typeof entry.createdAt === "string",
            ),
            settingsRef.current.historyRetentionDays,
          ),
        );
      });
    void initialized.current.catch((cause) => {
      if (active) setError(String(cause));
    });
    return () => {
      active = false;
      mounted.current = false;
    };
  }, [publish]);

  const mutate = useCallback(
    (change: (current: HistoryEntry[]) => HistoryEntry[] | null) => {
      const operation = queue.current.then(async () => {
        await initialized.current;
        const next = change(entriesRef.current);
        if (next === null) return "not-requested" as const;
        publish(next);
        await diagnostics.measure("storage.history", async () => {
          const store = await load(STORE_PATH, {
            defaults: { entries: [] },
            autoSave: false,
          });
          await store.set("entries", next);
          await store.save();
        });
        if (mounted.current) setError(null);
        return "saved" as const;
      });
      queue.current = operation.catch((cause) => {
        if (mounted.current) setError(String(cause));
      });
      return operation;
    },
    [publish],
  );

  const add = useCallback(
    (
      text: string,
      sessionId: string = crypto.randomUUID(),
      selected = settingsRef.current,
    ) =>
      mutate((existing) => {
        const current = settingsRef.current;
        if (!current.historyEnabled || !text.trim()) return null;
        return pruneHistory(
          [
            {
              id: sessionId,
              text,
              createdAt:
                existing.find((entry) => entry.id === sessionId)?.createdAt ??
                new Date().toISOString(),
              modelId: selected.model,
              language: selected.language,
            },
            ...existing.filter((entry) => entry.id !== sessionId),
          ],
          current.historyRetentionDays,
        );
      }),
    [mutate],
  );
  const remove = useCallback(
    (id: string) => {
      void mutate((existing) =>
        existing.filter((entry) => entry.id !== id),
      ).catch(() => undefined);
    },
    [mutate],
  );
  const clear = useCallback(() => {
    void mutate(() => []).catch(() => undefined);
  }, [mutate]);
  return { entries, error, add, remove, clear };
}
