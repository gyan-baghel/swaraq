import { listen } from "@tauri-apps/api/event";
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
import type { HudState } from "../windows/Hud";

export type Appearance = "light" | "dark" | "system";

interface AppContextValue {
  appearance: Appearance;
  dark: boolean;
  dictation: ReturnType<typeof useDictation>;
  error: string | null;
  history: ReturnType<typeof useHistory>;
  level: number;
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
  const [transcript, setTranscript] = useState("");
  const [partial, setPartial] = useState("");
  const [level, setLevel] = useState(0);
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

  useEffect(() => {
    const pending = listen<HudState>("dictation-state", (event) => {
      setLevel(event.payload.level);
      if (event.payload.phase === "listening") setPartial(event.payload.text);
    });
    return () => void pending.then((unlisten) => unlisten());
  }, []);

  const toggleScratchpad = useCallback(async () => {
    setError(null);
    if (!dictation.active) {
      setPartial("");
      await dictation.toggle({ insert: false, hud: false });
      return;
    }
    await dictation.toggle();
    setLevel(0);
  }, [dictation]);

  useEffect(() => {
    if (!dictation.lastTranscript) return;
    setTranscript(dictation.lastTranscript);
    setPartial("");
  }, [dictation.lastTranscript]);

  useEffect(() => {
    if (dictation.error) setError(dictation.error);
  }, [dictation.error]);

  const value = useMemo<AppContextValue>(
    () => ({
      appearance,
      dark,
      dictation,
      error,
      history,
      level,
      model,
      models,
      ready,
      refreshModels,
      reset,
      settings,
      shown: partial || transcript,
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
      level,
      model,
      models,
      partial,
      ready,
      refreshModels,
      reset,
      settings,
      toggleScratchpad,
      transcript,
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
