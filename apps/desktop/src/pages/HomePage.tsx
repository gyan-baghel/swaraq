import { AlertCircle, Loader2, Mic, Square } from "lucide-react";
import { useState } from "react";
import { useApp } from "../app/AppProvider";
import { Kbd } from "../components/SettingsControls";
import { HOLD_KEY_LABELS } from "../types";

export default function HomePage() {
  const { dictation, error, level, settings, shown, toggleScratchpad } =
    useApp();
  const recording = dictation.active;
  const [pending, setPending] = useState<"start" | "stop" | null>(null);

  // Both transitions are slow enough to look broken without feedback: starting
  // loads the model, and stopping decodes the utterance. `dictation.active`
  // only flips once the transition has already finished, so the intent has to
  // be tracked here.
  const toggle = async () => {
    setPending(recording ? "stop" : "start");
    try {
      await toggleScratchpad();
    } finally {
      setPending(null);
    }
  };

  const preparing = pending === "start";
  const finishing = pending === "stop";

  return (
    <main className="flex h-full min-h-0 flex-col overflow-hidden">
      <section className="flex min-h-0 flex-1 flex-col items-center justify-center gap-8 overflow-y-auto px-8 py-10">
        <div className="relative grid place-items-center">
          {recording && (
            <span
              aria-hidden="true"
              className="absolute size-32 rounded-full bg-primary/15 transition-transform duration-75"
              style={{ transform: `scale(${1 + Math.min(level * 3, 0.8)})` }}
            />
          )}
          <button
            type="button"
            aria-label={recording ? "Stop recording" : "Start recording"}
            aria-pressed={recording}
            disabled={preparing || finishing}
            onClick={() => void toggle()}
            className={[
              "relative grid size-28 place-items-center rounded-full border transition-colors",
              "focus-visible:outline-offset-4",
              recording
                ? "border-primary bg-primary text-on-primary"
                : "border-line bg-surface text-accent shadow-[0_10px_30px_-12px_rgba(22,24,43,0.35)] hover:border-line-strong hover:bg-raised disabled:opacity-60",
            ].join(" ")}
          >
            {preparing || finishing ? (
              <Loader2 className="size-10 animate-spin" strokeWidth={1.5} />
            ) : recording ? (
              <Square className="size-9" fill="currentColor" strokeWidth={0} />
            ) : (
              <Mic className="size-11" strokeWidth={1.5} />
            )}
          </button>
        </div>

        <div className="text-center">
          <h1 className="text-2xl font-semibold tracking-[-0.02em] text-ink">
            {preparing ? (
              "Preparing the model…"
            ) : finishing ? (
              "Transcribing…"
            ) : recording ? (
              "Listening…"
            ) : (
              <>
                Hold <Kbd size="lg">{HOLD_KEY_LABELS[settings.holdKey]}</Kbd>{" "}
                to dictate
              </>
            )}
          </h1>
          <p className="mx-auto mt-2 max-w-md text-sm leading-6 text-muted">
            {preparing
              ? "The speech model is loading into memory. This only happens once per session."
              : finishing
                ? "Turning what you said into text."
                : recording
                  ? "Speak freely. Click the microphone again to stop."
                  : "Speak, then release — Swaraq types the text into whatever window you are in."}
          </p>
        </div>

        {shown && (
          <p
            aria-live="polite"
            className="max-h-32 max-w-xl overflow-y-auto text-center text-base leading-7 whitespace-pre-wrap text-muted"
          >
            {shown}
          </p>
        )}
      </section>

      {error && (
        <div
          role="alert"
          className="flex shrink-0 items-start gap-2 border-t border-line bg-danger-soft px-5 py-3 text-sm text-danger"
        >
          <AlertCircle aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
          <span className="min-w-0 flex-1 leading-6">{error}</span>
        </div>
      )}
    </main>
  );
}
