import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useDictation } from "../hooks/useDictation";
import { useHistory } from "../hooks/useHistory";
import { useSettings } from "../hooks/useSettings";
import { useAppearance } from "../hooks/useAppearance";
import type { Appearance } from "../services/settings";
export type { Appearance } from "../services/settings";
import { listModels } from "../services/transcription";
import type { AppSettings, ModelInfo } from "../types";

interface AppContextValue {
  appearance: Appearance;
  dark: boolean;
  dictation: ReturnType<typeof useDictation>;
  error: string | null;
  history: ReturnType<typeof useHistory>;
  model: ModelInfo | undefined;
  models: ModelInfo[];
  ready: boolean;
  refreshModels: () => Promise<void>;
  reset: () => void;
  settings: AppSettings;
  shown: string;
  toggleScratchpad: () => Promise<void>;
  update: (patch: Partial<AppSettings>) => Promise<boolean>;
  storage: ReturnType<typeof useSettings>;
  updateAppearance: (appearance: Appearance) => void;
}

const AppContext = createContext<AppContextValue | null>(null);

export function AppProvider({ children }: { children: ReactNode }) {
  const [error, setError] = useState<string | null>(null);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const storage = useSettings();
  const { settings, update, reset, ready, migrateAppearance } = storage;
  const appearance = settings.appearance;
  const dark = useAppearance(appearance);
  const history = useHistory(settings);
  const dictation = useDictation(ready);

  const model = models.find((item) => item.id === settings.model);
  useEffect(() => {
    if (!ready) return;
    try {
      const value = localStorage.getItem("swaraq-appearance");
      void migrateAppearance(
        value === "dark" || value === "light" ? value : "system",
      );
    } catch {
      /* Browser storage may be unavailable; backend defaults remain active. */
    }
  }, [ready, migrateAppearance]);

  const updateAppearance = useCallback(
    (value: Appearance) => {
      void update({ appearance: value });
    },
    [update],
  );

  const refreshModels = useCallback(async () => {
    try {
      setModels(await listModels());
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  }, []);

  useEffect(() => {
    void refreshModels();
  }, [refreshModels]);

  const toggleScratchpad = useCallback(async () => {
    setError(null);
    await dictation.toggle({ insert: false, hud: false });
  }, [dictation]);

  const value = useMemo<AppContextValue>(
    () => ({
      appearance,
      dark,
      dictation,
      error: error ?? dictation.error ?? storage.error ?? history.error,
      storage,
      history,
      model,
      models,
      ready,
      refreshModels,
      reset,
      settings,
      shown: [dictation.lastTranscript, dictation.snapshot.partialText]
        .filter(Boolean)
        .join(" "),
      toggleScratchpad,
      update,
      updateAppearance,
    }),
    [
      appearance,
      dark,
      dictation,
      error,
      history,
      model,
      models,
      ready,
      refreshModels,
      reset,
      settings,
      storage,
      toggleScratchpad,
      update,
      updateAppearance,
    ],
  );

  return <AppContext.Provider value={value}>{children}</AppContext.Provider>;
}

export function useApp() {
  const context = useContext(AppContext);
  if (!context) throw new Error("useApp must be used inside AppProvider");
  return context;
}
