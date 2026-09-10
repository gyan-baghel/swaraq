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
import { setHoldKey } from "../services/insertion";
import { listModels } from "../services/transcription";
import type { AppSettings, ModelInfo } from "../types";

export type Appearance = "light" | "dark" | "system";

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
  update: (patch: Partial<AppSettings>) => void;
  updateAppearance: (appearance: Appearance) => void;
}

const AppContext = createContext<AppContextValue | null>(null);

export function AppProvider({ children }: { children: ReactNode }) {
  const [error, setError] = useState<string | null>(null);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [appearance, setAppearance] = useState<Appearance>(
    () =>
      (localStorage.getItem("swaraq-appearance") as Appearance | null) ??
      "system",
  );
  const [systemDark, setSystemDark] = useState(
    () => window.matchMedia("(prefers-color-scheme: dark)").matches,
  );
  const { settings, update, reset, ready } = useSettings();
  const history = useHistory(settings);
  const dictation = useDictation(settings, history.add);

  const model = models.find((item) => item.id === settings.model);
  const dark = appearance === "dark" || (appearance === "system" && systemDark);

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const sync = (event: MediaQueryListEvent) => setSystemDark(event.matches);
    media.addEventListener("change", sync);
    return () => media.removeEventListener("change", sync);
  }, []);

  // The shell div carries `dark` for the component tree; the root element needs
  // it too so the page background behind the app — and `color-scheme`, which
  // native selects and scrollbars follow — matches the theme.
  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  const updateAppearance = useCallback((value: Appearance) => {
    setAppearance(value);
    localStorage.setItem("swaraq-appearance", value);
  }, []);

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

  useEffect(() => {
    if (!ready || models.length === 0) return;
    if (models.some((item) => item.id === settings.model)) return;
    const fallback = models.find((item) => item.isDefault) ?? models[0];
    update({ model: fallback.id });
  }, [models, ready, settings.model, update]);

  useEffect(() => {
    void setHoldKey(settings.holdKey).catch((cause) =>
      setError(
        `Could not restore the hold-to-talk key: ${cause instanceof Error ? cause.message : String(cause)}`,
      ),
    );
  }, [settings.holdKey]);

  const toggleScratchpad = useCallback(async () => {
    setError(null);
    await dictation.toggle({ insert: false, hud: false });
  }, [dictation]);

  const value = useMemo<AppContextValue>(
    () => ({
      appearance,
      dark,
      dictation,
      error: error ?? dictation.error ?? history.error,
      history,
      model,
      models,
      ready,
      refreshModels,
      reset,
      settings,
      shown: dictation.snapshot.partialText || dictation.lastTranscript,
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
