import { diagnostics } from "../lib/diagnostics";
import { useCallback, useEffect, useState } from "react";
import { load } from "@tauri-apps/plugin-store";
import { DEFAULT_SETTINGS, type AppSettings } from "../types";

const STORE_PATH = "settings.json";

/**
 * Keep only keys the current schema knows about.
 *
 * Settings persist across upgrades, so a store written by an older build can
 * carry fields that no longer exist (`recordingQuality`, `punctuation`) and
 * values that are no longer valid. Dropping unknown keys here stops them
 * living in the file forever; `model` is validated separately against the
 * backend catalog, which this hook cannot see.
 */
export function sanitizeSettings(saved: unknown): Partial<AppSettings> {
  if (!saved || typeof saved !== "object") return {};
  const source = saved as Record<string, unknown>;
  const out: Partial<AppSettings> = {};
  const strings = ["model", "language", "microphoneId"] as const;
  const booleans = ["confirmDiscard", "showHud", "historyEnabled"] as const;
  for (const key of strings)
    if (typeof source[key] === "string") out[key] = source[key];
  for (const key of booleans)
    if (typeof source[key] === "boolean") out[key] = source[key];
  if (source.insertMethod === "paste" || source.insertMethod === "type")
    out.insertMethod = source.insertMethod;
  if (
    source.outputFormatting === "verbatim" ||
    source.outputFormatting === "sentence"
  )
    out.outputFormatting = source.outputFormatting;
  if (
    source.holdKey === "right-ctrl" ||
    source.holdKey === "right-alt" ||
    source.holdKey === "caps-lock"
  )
    out.holdKey = source.holdKey;
  if (
    source.historyRetentionDays === null ||
    source.historyRetentionDays === 7 ||
    source.historyRetentionDays === 30 ||
    source.historyRetentionDays === 90
  )
    out.historyRetentionDays = source.historyRetentionDays;
  if (Array.isArray(source.customVocabulary)) {
    out.customVocabulary = source.customVocabulary.filter(
      (entry): entry is AppSettings["customVocabulary"][number] => {
        if (!entry || typeof entry !== "object") return false;
        const value = entry as Record<string, unknown>;
        return (
          typeof value.id === "string" &&
          typeof value.source === "string" &&
          value.source.trim().length > 0 &&
          typeof value.replacement === "string"
        );
      },
    );
  }
  return out;
}

export function useSettings() {
  const [settings, setSettingsState] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    let active = true;
    load(STORE_PATH, {
      defaults: { settings: DEFAULT_SETTINGS },
      autoSave: 150,
    })
      .then((store) => store.get<Partial<AppSettings>>("settings"))
      .then((saved) => {
        if (active && saved)
          setSettingsState({ ...DEFAULT_SETTINGS, ...sanitizeSettings(saved) });
      })
      .catch(() => undefined)
      .finally(() => active && setReady(true));
    return () => {
      active = false;
    };
  }, []);

  const update = useCallback((patch: Partial<AppSettings>) => {
    setSettingsState((current) => {
      const next = { ...current, ...patch };
      void load(STORE_PATH, {
        defaults: { settings: DEFAULT_SETTINGS },
        autoSave: 150,
      })
        .then((store) =>
          diagnostics.measure("storage.settings", () =>
            store.set("settings", next),
          ),
        )
        .catch(() => undefined);
      return next;
    });
  }, []);

  const reset = useCallback(() => update(DEFAULT_SETTINGS), [update]);
  return { settings, update, reset, ready };
}
