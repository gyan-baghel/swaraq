import { useCallback, useEffect, useState } from "react";
import { load } from "@tauri-apps/plugin-store";
import { DEFAULT_SETTINGS, type AppSettings } from "../types";

const STORE_PATH = "settings.json";

export function useSettings() {
  const [settings, setSettingsState] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    let active = true;
    load(STORE_PATH, { defaults: { settings: DEFAULT_SETTINGS }, autoSave: 150 })
      .then((store) => store.get<Partial<AppSettings>>("settings"))
      .then((saved) => {
        if (active && saved) setSettingsState({ ...DEFAULT_SETTINGS, ...saved });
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
      void load(STORE_PATH, { defaults: { settings: DEFAULT_SETTINGS }, autoSave: 150 })
        .then((store) => store.set("settings", next))
        .catch(() => undefined);
      return next;
    });
  }, []);

  const reset = useCallback(() => update(DEFAULT_SETTINGS), [update]);
  return { settings, update, reset, ready };
}
