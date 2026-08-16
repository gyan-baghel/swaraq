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
  for (const key of Object.keys(DEFAULT_SETTINGS) as (keyof AppSettings)[]) {
    const value = source[key];
    if (typeof value === typeof DEFAULT_SETTINGS[key]) {
      // Safe: the runtime type matches the default's type for this key.
      (out as Record<string, unknown>)[key] = value;
    }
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
        .then((store) => store.set("settings", next))
        .catch(() => undefined);
      return next;
    });
  }, []);

  const reset = useCallback(() => update(DEFAULT_SETTINGS), [update]);
  return { settings, update, reset, ready };
}
