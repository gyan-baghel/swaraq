import { useCallback } from "react";
import { DEFAULT_SETTINGS, type AppSettings } from "../types";
import {
  settingsTransport,
  settingsUpdate,
  settingsReset,
  settingsRetry,
  importAppearance,
  type Settings,
  type Appearance,
} from "../services/settings";
import { useStorage } from "./useStorage";

/** Legacy baseline helper, unused by application consumers. Phase 4 removes it
 * after migrating the remaining historical tests; Rust validates all writes. */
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
  const state = useStorage(settingsTransport, {
    ...DEFAULT_SETTINGS,
    appearance: "system",
  } as Settings);
  const { perform, snapshot } = state;
  const update = useCallback(
    async (patch: Partial<Settings>) => {
      const result = await perform(() => settingsUpdate(patch));
      return (
        result !== null &&
        result.persistence === "saved" &&
        !result.applicationError
      );
    },
    [perform],
  );
  const reset = useCallback(async () => {
    await perform(settingsReset);
  }, [perform]);
  const migrateAppearance = useCallback(
    (appearance: Appearance) => perform(() => importAppearance(appearance)),
    [perform],
  );
  const retry = async () => {
    if (!snapshot.ready && !snapshot.error) {
      state.reconnect();
      return;
    }
    await perform(() =>
      settingsRetry(
        !snapshot.ready
          ? "load"
          : snapshot.persistence === "unsaved"
            ? "save"
            : "apply",
      ),
    );
  };
  return {
    settings: snapshot.value,
    ready: snapshot.ready,
    update,
    reset,
    migrateAppearance,
    retry,
    error: state.error,
    snapshot,
  };
}
