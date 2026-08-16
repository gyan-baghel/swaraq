import {
  Check,
  ChevronDown,
  Copy,
  Gauge,
  Languages,
  Mic,
  Radio,
  RotateCcw,
  Settings,
  Shield,
  Sparkles,
  Square,
  X,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { useSettings } from "./hooks/useSettings";
import { AudioRecorder } from "./services/audioRecorder";
import type { AppSettings, RecordingStatus } from "./types";

function App() {
  const recorder = useRef(new AudioRecorder());
  const [status, setStatus] = useState<RecordingStatus>("idle");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [failed, setFailed] = useState(false);
  const { settings, update, reset, ready } = useSettings();
  const active = status === "recording" || status === "requesting-permission";

  const start = useCallback(async () => {
    setFailed(false);
    setStatus("requesting-permission");
    try {
      await recorder.current.requestPermission(settings.microphoneId);
      recorder.current.start((result) => {
        URL.revokeObjectURL(result.url);
        setStatus("idle");
      });
      setStatus("recording");
    } catch {
      setFailed(true);
      setStatus("error");
    }
  }, [settings.microphoneId]);

  const stop = useCallback(() => {
    recorder.current.stop();
    setStatus("processing");
  }, []);

  useEffect(() => {
    const shortcut = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || !event.shiftKey || event.code !== "Space") return;
      event.preventDefault();
      if (status === "recording") stop();
      else if (!active) void start();
    };
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, [active, start, status, stop]);

  useEffect(() => () => recorder.current.dispose(), []);

  return (
    <main className="relative grid min-h-screen place-items-center overflow-hidden bg-black text-white">
      <button
        type="button"
        aria-label={status === "recording" ? "Stop recording" : "Start recording"}
        aria-pressed={status === "recording"}
        disabled={status === "requesting-permission" || status === "processing"}
        onClick={status === "recording" ? stop : () => void start()}
        className={[
          "group relative grid size-48 place-items-center rounded-full border transition-all duration-500",
          "focus-visible:outline-2 focus-visible:outline-offset-8 focus-visible:outline-white",
          "disabled:cursor-wait disabled:opacity-50",
          status === "recording"
            ? "border-white bg-white text-black shadow-[0_0_90px_rgba(255,255,255,0.28)]"
            : "border-white/15 bg-black text-white hover:scale-[1.03] hover:border-white/40 hover:bg-white hover:text-black",
          failed ? "border-red-500/70" : "",
        ].join(" ")}
      >
        {status === "recording" ? (
          <Square className="size-16" fill="currentColor" strokeWidth={1.4} />
        ) : (
          <Mic className="size-20" strokeWidth={1.15} />
        )}
        {status === "recording" && (
          <span className="absolute inset-[-18px] -z-10 animate-ping rounded-full border border-white/15" />
        )}
      </button>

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
          onClose={() => setSettingsOpen(false)}
        />
      )}
    </main>
  );
}

function SettingsPanel({
  settings,
  update,
  reset,
  ready,
  onClose,
}: {
  settings: AppSettings;
  update: (patch: Partial<AppSettings>) => void;
  reset: () => void;
  ready: boolean;
  onClose: () => void;
}) {
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);

  useEffect(() => {
    const close = (event: KeyboardEvent) => event.key === "Escape" && onClose();
    window.addEventListener("keydown", close);
    return () => window.removeEventListener("keydown", close);
  }, [onClose]);

  const findMicrophones = async () => {
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      stream.getTracks().forEach((track) => track.stop());
      const all = await navigator.mediaDevices.enumerateDevices();
      setDevices(all.filter((device) => device.kind === "audioinput"));
    } catch {
      setDevices([]);
    }
  };

  return (
    <div className="fixed inset-0 z-20 flex justify-end bg-black/70 backdrop-blur-sm" onMouseDown={onClose}>
      <section
        aria-label="Settings"
        className="h-full w-full max-w-sm overflow-y-auto border-l border-white/10 bg-black p-6 shadow-[-30px_0_80px_rgba(0,0,0,0.8)]"
        onMouseDown={(event) => event.stopPropagation()}
      >
        <div className="mb-10 flex items-center justify-between">
          <span className="text-white/35">{ready && <Check className="size-4" />}</span>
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
            <Select
              label="Model"
              value={settings.model}
              onChange={(model) => update({ model: model as AppSettings["model"] })}
            >
              <option value="tiny">Tiny</option>
              <option value="base">Base</option>
              <option value="small">Small</option>
              <option value="medium">Medium</option>
              <option value="large-v3">Large v3</option>
            </Select>
          </Control>

          <Control icon={<Languages />} label="Language">
            <Select label="Language" value={settings.language} onChange={(language) => update({ language })}>
              <option value="auto">Auto</option>
              <option value="en">English</option>
              <option value="hi">Hindi</option>
              <option value="es">Spanish</option>
              <option value="fr">French</option>
              <option value="de">German</option>
              <option value="ja">Japanese</option>
            </Select>
          </Control>

          <Control icon={<Radio />} label="Microphone">
            <div className="flex items-center gap-2">
              <Select
                label="Microphone"
                value={settings.microphoneId}
                onChange={(microphoneId) => update({ microphoneId })}
              >
                <option value="default">Default</option>
                {devices.map((device, index) => (
                  <option key={device.deviceId} value={device.deviceId}>
                    {device.label || "Input " + (index + 1)}
                  </option>
                ))}
              </Select>
              <button
                type="button"
                aria-label="Find microphones"
                onClick={() => void findMicrophones()}
                className="grid size-10 shrink-0 place-items-center rounded-xl border border-white/10 text-white/50 hover:text-white"
              >
                <Radio className="size-4" />
              </button>
            </div>
          </Control>

          <Control icon={<Gauge />} label="Quality">
            <Select
              label="Quality"
              value={settings.recordingQuality}
              onChange={(recordingQuality) =>
                update({ recordingQuality: recordingQuality as AppSettings["recordingQuality"] })
              }
            >
              <option value="compact">Compact</option>
              <option value="standard">Standard</option>
              <option value="high">High</option>
            </Select>
          </Control>

          <Control icon={<Copy />} label="Auto copy">
            <Toggle checked={settings.autoCopy} onChange={(autoCopy) => update({ autoCopy })} label="Auto copy" />
          </Control>

          <Control icon={<Shield />} label="Confirm discard">
            <Toggle
              checked={settings.confirmDiscard}
              onChange={(confirmDiscard) => update({ confirmDiscard })}
              label="Confirm discard"
            />
          </Control>
        </div>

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

function Control({ icon, label, children }: { icon: ReactNode; label: string; children: ReactNode }) {
  return (
    <div className="flex min-h-16 items-center gap-4 rounded-2xl border border-white/[0.08] px-4">
      <span title={label} className="text-white/35 [&>svg]:size-4 [&>svg]:stroke-[1.5]">{icon}</span>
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
      <span className={["size-4 rounded-full", checked ? "bg-black" : "bg-white/60"].join(" ")} />
    </button>
  );
}

export default App;
