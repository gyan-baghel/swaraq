import { listen } from "@tauri-apps/api/event";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
  Check,
  ChevronDown,
  Copy,
  Download,
  Eye,
  Keyboard,
  Languages,
  Mic,
  Power,
  Radio,
  RotateCcw,
  Settings,
  Shield,
  Sparkles,
  Square,
  Trash2,
  X,
} from "lucide-react";
import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useDictation } from "./hooks/useDictation";
import { useSettings } from "./hooks/useSettings";
import {
  audioDevices,
  autostartEnabled,
  setAutostart,
  grantInputAccess,
  inputAccessScript,
  inputAccessStatus,
  insertionCapabilities,
  type Capabilities,
  type InputAccessStatus,
} from "./services/insertion";
import {
  downloadModel,
  formatBytes,
  listModels,
  modelLanguages,
  unloadModel,
} from "./services/transcription";
import type { AppSettings, ModelInfo } from "./types";
import type { HudState } from "./windows/Hud";

function App() {
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [transcript, setTranscript] = useState("");
  const [copied, setCopied] = useState(false);
  const [level, setLevel] = useState(0);
  const [partial, setPartial] = useState("");
  const [models, setModels] = useState<ModelInfo[]>([]);
  const { settings, update, reset, ready } = useSettings();
  const dictation = useDictation(settings);

  const model = models.find((m) => m.id === settings.model);
  const recording = dictation.active;

  const refreshModels = useCallback(async () => {
    try {
      setModels(await listModels());
    } catch (cause) {
      setError(String(cause));
    }
  }, []);

  useEffect(() => {
    void refreshModels();
  }, [refreshModels]);

  // A store written by an older build can name a model that no longer exists
  // (the Whisper sizes this app used to ship). Fall back rather than leaving
  // the user pointed at a model the backend will reject.
  useEffect(() => {
    if (!ready || models.length === 0) return;
    if (models.some((m) => m.id === settings.model)) return;
    const fallback = models.find((m) => m.isDefault) ?? models[0];
    update({ model: fallback.id });
  }, [models, ready, settings.model, update]);

  // Level and partial text are produced by the Rust worker; the same event
  // drives the HUD. Listening here keeps the main window in step when it is
  // the visible surface.
  useEffect(() => {
    const pending = listen<HudState>("dictation-state", (event) => {
      setLevel(event.payload.level);
      if (event.payload.phase === "listening") setPartial(event.payload.text);
    });
    return () => {
      void pending.then((unlisten) => unlisten());
    };
  }, []);

  /** In-app recording: transcribe and show, rather than typing elsewhere. */
  const toggleScratchpad = useCallback(async () => {
    setError(null);
    setCopied(false);
    if (!dictation.active) {
      setPartial("");
      await dictation.toggle({ insert: false, hud: false });
      return;
    }
    await dictation.toggle();
    setLevel(0);
  }, [dictation]);

  useEffect(() => {
    if (dictation.lastTranscript) {
      setTranscript(dictation.lastTranscript);
      setPartial("");
    }
  }, [dictation.lastTranscript]);

  useEffect(() => {
    if (dictation.error) setError(dictation.error);
  }, [dictation.error]);

  const copy = async () => {
    await writeText(transcript);
    setCopied(true);
  };

  const clear = () => {
    if (
      transcript &&
      settings.confirmDiscard &&
      !confirm("Discard this transcript?")
    )
      return;
    setTranscript("");
    setPartial("");
    setCopied(false);
  };

  const shown = partial || transcript;

  return (
    <main className="relative grid min-h-screen grid-rows-[1fr_auto] overflow-hidden bg-black text-white">
      <div className="flex flex-col items-center justify-center gap-10 px-8 py-12">
        <div className="relative grid place-items-center">
          {recording && (
            <span
              aria-hidden
              className="absolute rounded-full bg-white/10 transition-transform duration-75"
              style={{
                width: 192,
                height: 192,
                transform: `scale(${1 + Math.min(level * 3, 0.65)})`,
              }}
            />
          )}
          <button
            type="button"
            aria-label={recording ? "Stop recording" : "Start recording"}
            aria-pressed={recording}
            onClick={() => void toggleScratchpad()}
            className={[
              "group relative grid size-48 place-items-center rounded-full border transition-all duration-500",
              "focus-visible:outline-2 focus-visible:outline-offset-8 focus-visible:outline-white",
              recording
                ? "border-white bg-white text-black shadow-[0_0_90px_rgba(255,255,255,0.28)]"
                : "border-white/15 bg-black text-white hover:scale-[1.03] hover:border-white/40 hover:bg-white hover:text-black",
              error ? "border-red-500/70" : "",
            ].join(" ")}
          >
            {recording ? (
              <Square
                className="size-16"
                fill="currentColor"
                strokeWidth={1.4}
              />
            ) : (
              <Mic className="size-20" strokeWidth={1.15} />
            )}
          </button>
        </div>

        <p
          aria-live="polite"
          className="h-5 text-xs tracking-wide text-white/40"
        >
          {recording && "Listening — press again to transcribe"}
          {!recording && !shown && "Ctrl/Cmd + Shift + Space"}
          {!recording && shown && (copied ? "Copied to clipboard" : "Done")}
        </p>

        {error && (
          <p
            role="alert"
            className="max-w-md text-center text-xs leading-relaxed text-red-400/90"
          >
            {error}
          </p>
        )}

        {model && !model.installed && (
          <ModelPrompt model={model} onDownloaded={refreshModels} />
        )}

        {model?.installed && (
          <DictationBar
            active={dictation.active}
            error={dictation.error}
            streaming={model.streaming}
            onToggle={() => void dictation.toggle()}
          />
        )}
      </div>

      {shown && (
        <section
          aria-label="Transcript"
          className="mx-auto mb-24 w-full max-w-2xl px-8"
        >
          <div className="rounded-2xl border border-white/10 bg-white/[0.02] p-5">
            <p className="max-h-52 overflow-y-auto text-sm leading-relaxed whitespace-pre-wrap text-white/85">
              {shown}
            </p>
            {!partial && (
              <div className="mt-4 flex items-center gap-2 border-t border-white/[0.08] pt-3">
                <button
                  type="button"
                  onClick={() => void copy()}
                  className="flex items-center gap-2 rounded-full border border-white/10 px-3 py-1.5 text-xs text-white/60 transition hover:border-white/30 hover:text-white"
                >
                  {copied ? (
                    <Check className="size-3.5" />
                  ) : (
                    <Copy className="size-3.5" />
                  )}
                  {copied ? "Copied" : "Copy"}
                </button>
                <button
                  type="button"
                  onClick={clear}
                  aria-label="Clear transcript"
                  className="ml-auto grid size-8 place-items-center rounded-full border border-white/10 text-white/40 transition hover:border-white/30 hover:text-white"
                >
                  <Trash2 className="size-3.5" />
                </button>
              </div>
            )}
          </div>
        </section>
      )}

      <button
        type="button"
        aria-label="Open settings"
        onClick={() => setSettingsOpen(true)}
        className="fixed right-7 bottom-7 grid size-12 place-items-center rounded-full border border-white/10 bg-black text-white/55 transition hover:border-white/30 hover:text-white focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-white"
      >
        <Settings className="size-5" strokeWidth={1.5} />
      </button>

      {settingsOpen && (
        <SettingsPanel
          settings={settings}
          update={update}
          reset={reset}
          ready={ready}
          models={models}
          onModelsChanged={refreshModels}
          onClose={() => setSettingsOpen(false)}
        />
      )}
    </main>
  );
}

/**
 * Entry point for dictation from the main window.
 *
 * Dictation is normally started by the global hotkey while another app has
 * focus — this is here so the feature is discoverable, and so it can be tried
 * before a shortcut is installed.
 */
function DictationBar({
  active,
  error,
  streaming,
  onToggle,
}: {
  active: boolean;
  error: string | null;
  streaming: boolean;
  onToggle: () => void;
}) {
  if (!streaming) {
    return (
      <p className="max-w-sm text-center text-[11px] leading-relaxed text-white/30">
        This model transcribes a finished recording in one pass. Choose a
        Nemotron model to dictate into other apps.
      </p>
    );
  }

  return (
    <div className="flex flex-col items-center gap-2">
      <button
        type="button"
        onClick={onToggle}
        aria-pressed={active}
        className={[
          "flex items-center gap-2 rounded-full border px-4 py-2 text-xs transition",
          active
            ? "border-red-400/60 text-red-300"
            : "border-white/15 text-white/60 hover:border-white/40 hover:text-white",
        ].join(" ")}
      >
        <Keyboard className="size-3.5" />
        {active ? "Stop dictating" : "Dictate into another app"}
      </button>
      {error && (
        <span className="max-w-sm text-center text-xs text-red-400/90">
          {error}
        </span>
      )}
    </div>
  );
}

/** Inline call to action when the selected model has not been fetched yet. */
function ModelPrompt({
  model,
  onDownloaded,
}: {
  model: ModelInfo;
  onDownloaded: () => void;
}) {
  const [progress, setProgress] = useState<number | null>(null);
  const [failed, setFailed] = useState<string | null>(null);

  const run = async () => {
    setFailed(null);
    setProgress(0);
    try {
      await downloadModel(model.id, (update) => {
        if (update.event === "progress" && update.total > 0) {
          setProgress(update.received / update.total);
        } else if (update.event === "failed") {
          setFailed(update.message);
        }
      });
      onDownloaded();
    } catch (cause) {
      setFailed(String(cause));
    } finally {
      setProgress(null);
    }
  };

  if (progress !== null) {
    return (
      <div className="w-full max-w-sm">
        <div className="mb-2 flex justify-between text-xs text-white/45">
          <span>Downloading {model.label}</span>
          <span>{Math.round(progress * 100)}%</span>
        </div>
        <div className="h-1 overflow-hidden rounded-full bg-white/10">
          <div
            className="h-full bg-white transition-[width] duration-300"
            style={{ width: `${Math.round(progress * 100)}%` }}
          />
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-col items-center gap-2">
      <button
        type="button"
        onClick={() => void run()}
        className="flex items-center gap-2 rounded-full border border-white/15 px-4 py-2 text-xs text-white/70 transition hover:border-white/40 hover:text-white"
      >
        <Download className="size-3.5" />
        Download {model.label} · {formatBytes(model.bytes)}
      </button>
      {failed && <span className="text-xs text-red-400/90">{failed}</span>}
    </div>
  );
}

function SettingsPanel({
  settings,
  update,
  reset,
  ready,
  models,
  onModelsChanged,
  onClose,
}: {
  settings: AppSettings;
  update: (patch: Partial<AppSettings>) => void;
  reset: () => void;
  ready: boolean;
  models: ModelInfo[];
  onModelsChanged: () => void;
  onClose: () => void;
}) {
  const [devices, setDevices] = useState<string[]>([]);
  const [capabilities, setCapabilities] = useState<Capabilities | null>(null);
  const [languages, setLanguages] = useState<string[]>([]);

  const selected = useMemo(
    () => models.find((m) => m.id === settings.model),
    [models, settings.model],
  );

  useEffect(() => {
    const close = (event: KeyboardEvent) => event.key === "Escape" && onClose();
    window.addEventListener("keydown", close);
    return () => window.removeEventListener("keydown", close);
  }, [onClose]);

  useEffect(() => {
    let active = true;
    modelLanguages(settings.model)
      .then((list) => active && setLanguages(list))
      .catch(() => active && setLanguages([]));
    return () => {
      active = false;
    };
  }, [settings.model]);

  // Models are ~0.6-2.5 GB resident. The backend would evict the old one on
  // the next transcription anyway, but doing it at the moment of choosing
  // returns the memory immediately instead of holding it until the user speaks.
  const chooseModel = (model: string) => {
    update({ model });
    void unloadModel().catch(() => undefined);
  };

  useEffect(() => {
    let live = true;
    insertionCapabilities()
      .then((c) => live && setCapabilities(c))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, []);

  // Devices come from the native audio backend, not the webview: enumerating
  // through `navigator.mediaDevices` would need microphone permission just to
  // learn the names, and the webview no longer touches the microphone at all.
  useEffect(() => {
    let live = true;
    audioDevices()
      .then((found) => live && setDevices(found))
      .catch(() => live && setDevices([]));
    return () => {
      live = false;
    };
  }, []);

  return (
    <div
      className="fixed inset-0 z-20 flex justify-end bg-black/70 backdrop-blur-sm"
      onMouseDown={onClose}
    >
      <section
        aria-label="Settings"
        className="h-full w-full max-w-sm overflow-y-auto border-l border-white/10 bg-black p-6 shadow-[-30px_0_80px_rgba(0,0,0,0.8)]"
        onMouseDown={(event) => event.stopPropagation()}
      >
        <div className="mb-10 flex items-center justify-between">
          <span className="text-white/35">
            {ready && <Check className="size-4" />}
          </span>
          <button
            type="button"
            aria-label="Close settings"
            onClick={onClose}
            className="grid size-10 place-items-center rounded-full border border-white/10 text-white/55 transition hover:text-white"
          >
            <X className="size-4" />
          </button>
        </div>

        <div className="space-y-3">
          <Control icon={<Sparkles />} label="Model">
            <Select label="Model" value={settings.model} onChange={chooseModel}>
              {models.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.label}
                  {m.installed ? "" : ` · ${formatBytes(m.bytes)}`}
                </option>
              ))}
            </Select>
          </Control>

          {selected && (
            <p className="px-4 text-[11px] leading-relaxed text-white/30">
              {selected.detail}
              {selected.installed ? " · installed" : ` · not downloaded`}
            </p>
          )}

          {selected && !selected.installed && (
            <div className="px-4">
              <ModelPrompt model={selected} onDownloaded={onModelsChanged} />
            </div>
          )}

          {languages.length > 0 && (
            <Control icon={<Languages />} label="Language">
              <Select
                label="Language"
                value={settings.language}
                onChange={(language) => update({ language })}
              >
                {languages.map((code) => (
                  <option key={code} value={code}>
                    {code === "auto" ? "Auto-detect" : code}
                  </option>
                ))}
              </Select>
            </Control>
          )}

          <Control icon={<Radio />} label="Microphone">
            <div className="flex items-center gap-2">
              <Select
                label="Microphone"
                value={settings.microphoneId}
                onChange={(microphoneId) => update({ microphoneId })}
              >
                <option value="default">System default</option>
                {devices.map((name) => (
                  <option key={name} value={name}>
                    {name}
                  </option>
                ))}
              </Select>
              <button
                type="button"
                aria-label="Refresh microphones"
                onClick={() =>
                  void audioDevices()
                    .then(setDevices)
                    .catch(() => undefined)
                }
                className="grid size-10 shrink-0 place-items-center rounded-xl border border-white/10 text-white/50 hover:text-white"
              >
                <Radio className="size-4" />
              </button>
            </div>
          </Control>

          <Control icon={<Copy />} label="Auto copy">
            <Toggle
              checked={settings.autoCopy}
              onChange={(autoCopy) => update({ autoCopy })}
              label="Auto copy"
            />
          </Control>

          <Control icon={<Shield />} label="Confirm discard">
            <Toggle
              checked={settings.confirmDiscard}
              onChange={(confirmDiscard) => update({ confirmDiscard })}
              label="Confirm discard"
            />
          </Control>

          <Control icon={<Eye />} label="Show panel while dictating">
            <Toggle
              checked={settings.showHud}
              onChange={(showHud) => update({ showHud })}
              label="Show panel while dictating"
            />
          </Control>

          {capabilities?.honoursInsertMethod !== false && (
            <Control icon={<Keyboard />} label="Insert method">
              <Select
                label="Insert method"
                value={settings.insertMethod}
                onChange={(value) =>
                  update({ insertMethod: value as AppSettings["insertMethod"] })
                }
              >
                <option value="type">Type (keeps clipboard)</option>
                <option value="paste">Paste (faster, uses clipboard)</option>
              </Select>
            </Control>
          )}
        </div>

        <DictationSettings />

        <button
          type="button"
          aria-label="Reset settings"
          onClick={reset}
          className="mt-8 grid size-10 place-items-center rounded-full border border-white/10 text-white/40 transition hover:text-white"
        >
          <RotateCcw className="size-4" />
        </button>
      </section>
    </div>
  );
}

/**
 * Hold-to-talk status, and the one-time grant it depends on.
 *
 * There is no shortcut to install any more: the app watches the keyboard
 * directly, which is the only way to see a key being *released* on Wayland.
 */
function DictationSettings() {
  return (
    <div className="mt-8 space-y-3 border-t border-white/[0.08] pt-6">
      <p className="text-[10px] tracking-widest text-white/25 uppercase">
        Dictation
      </p>

      <div className="flex min-h-16 items-center gap-4 rounded-2xl border border-white/[0.08] px-4">
        <span className="text-white/35">
          <Keyboard className="size-4" strokeWidth={1.5} />
        </span>
        <div className="min-w-0 flex-1">
          <p className="text-xs text-white/70">Hold to talk</p>
          <p className="text-[11px] text-white/30">
            Hold <kbd className="text-white/50">Right Ctrl</kbd>, speak, release
          </p>
        </div>
      </div>

      <InputAccessPanel />
      <AutostartToggle />

      <p className="px-1 text-[11px] leading-relaxed text-white/25">
        Closing the window keeps Swaraq running in the tray so the hold key
        still works. Quit from the tray menu.
      </p>
    </div>
  );
}

/**
 * Launch at login.
 *
 * Off unless asked for: this is a background process holding a keyboard-read
 * grant, which is not something to add to someone's startup quietly.
 */
function AutostartToggle() {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    autostartEnabled()
      .then((v) => live && setEnabled(v))
      .catch(() => live && setEnabled(false));
    return () => {
      live = false;
    };
  }, []);

  if (enabled === null) return null;

  const change = async (next: boolean) => {
    setProblem(null);
    try {
      // Trust what the platform reports back, not what we asked for.
      setEnabled(await setAutostart(next));
    } catch (cause) {
      setProblem(cause instanceof Error ? cause.message : String(cause));
    }
  };

  return (
    <div className="space-y-1">
      <Control icon={<Power />} label="Start at login">
        <Toggle
          checked={enabled}
          onChange={(v) => void change(v)}
          label="Start at login"
        />
      </Control>
      {problem && <p className="px-4 text-[11px] text-red-400/90">{problem}</p>}
    </div>
  );
}

/**
 * The one-time grant that makes dictation work.
 *
 * Two halves: writing to /dev/uinput types the transcript, and reading the
 * keyboard detects the hold key. Either can be missing, so the status names
 * which. Handy leaves this to the user and silently does nothing when it has
 * not been done; this states exactly what is wrong and offers to fix it.
 */
function InputAccessPanel() {
  const [status, setStatus] = useState<InputAccessStatus | null>(null);
  const [script, setScript] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setStatus(await inputAccessStatus().catch(() => null));
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Not Linux, or the status could not be read: nothing to offer.
  if (!status) return null;

  const grant = async () => {
    setBusy(true);
    setProblem(null);
    try {
      setStatus(await grantInputAccess());
    } catch (cause) {
      setProblem(cause instanceof Error ? cause.message : String(cause));
      await refresh();
    } finally {
      setBusy(false);
    }
  };

  const toggleScript = async () => {
    if (script) return setScript(null);
    setScript(await inputAccessScript().catch(() => null));
  };

  return (
    <div className="space-y-2 rounded-2xl border border-white/[0.08] p-4">
      <div className="flex items-start gap-3">
        <span
          className={status.ready ? "text-emerald-400/80" : "text-amber-400/80"}
        >
          {status.ready ? (
            <Check className="size-4" />
          ) : (
            <Shield className="size-4" />
          )}
        </span>
        <div className="min-w-0 flex-1">
          <p className="text-xs text-white/70">Input access</p>
          <p className="mt-1 text-[11px] leading-relaxed text-white/40">
            {status.detail}
          </p>
        </div>
      </div>

      {!status.ready && (
        <>
          {/* Reading the keyboard is the sensitive half, so it is spelled out
              before the user is asked for a password rather than after. */}
          {!status.keyboardsReadable && (
            <p className="text-[11px] leading-relaxed text-amber-300/70">
              Hold-to-talk needs to read your keyboard. That means this app —
              and any program you run — can see everything you type, including
              passwords. Nothing is stored or sent anywhere, and only Right Ctrl
              is acted on.
            </p>
          )}
          <div className="flex flex-wrap items-center gap-2 pt-1">
            <button
              type="button"
              disabled={busy}
              onClick={() => void grant()}
              className="rounded-full border border-white/15 px-3 py-1.5 text-[11px] text-white/70 transition hover:border-white/40 hover:text-white disabled:opacity-40"
            >
              {busy ? "Waiting for authorisation…" : "Grant input access"}
            </button>
            <button
              type="button"
              onClick={() => void toggleScript()}
              className="text-[11px] text-white/35 underline-offset-2 hover:text-white/70 hover:underline"
            >
              {script ? "Hide" : "What will this run?"}
            </button>
          </div>
        </>
      )}

      {script && (
        <pre className="mt-2 max-h-48 overflow-auto rounded-lg bg-white/[0.03] p-3 text-[10px] leading-relaxed whitespace-pre-wrap text-white/50">
          {script}
        </pre>
      )}

      {problem && <p className="text-[11px] text-red-400/90">{problem}</p>}
    </div>
  );
}

function Control({
  icon,
  label,
  children,
}: {
  icon: ReactNode;
  label: string;
  children: ReactNode;
}) {
  return (
    <div className="flex min-h-16 items-center gap-4 rounded-2xl border border-white/[0.08] px-4">
      <span
        title={label}
        className="text-white/35 [&>svg]:size-4 [&>svg]:stroke-[1.5]"
      >
        {icon}
      </span>
      <div className="min-w-0 flex-1">{children}</div>
    </div>
  );
}

function Select({
  label,
  value,
  onChange,
  children,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  children: ReactNode;
}) {
  return (
    <label className="relative block">
      <span className="sr-only">{label}</span>
      <select
        value={value}
        onChange={(event) => onChange(event.target.value)}
        className="h-10 w-full appearance-none bg-black pr-7 text-right text-xs text-white/70 outline-none"
      >
        {children}
      </select>
      <ChevronDown className="pointer-events-none absolute top-1/2 right-0 size-3 -translate-y-1/2 text-white/30" />
    </label>
  );
}

function Toggle({
  checked,
  onChange,
  label,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-label={label}
      aria-checked={checked}
      onClick={() => onChange(!checked)}
      className={[
        "ml-auto flex h-6 w-10 rounded-full p-1 transition",
        checked ? "justify-end bg-white" : "justify-start bg-white/15",
      ].join(" ")}
    >
      <span
        className={[
          "size-4 rounded-full",
          checked ? "bg-black" : "bg-white/60",
        ].join(" ")}
      />
    </button>
  );
}

export default App;
