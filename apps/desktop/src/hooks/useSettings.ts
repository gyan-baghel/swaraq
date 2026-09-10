import { useCallback } from "react";
import { DEFAULT_SETTINGS } from "../types";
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
