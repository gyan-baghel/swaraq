import { AlertCircle, Loader2, Mic, Square } from "lucide-react";
import { useAudioLevel } from "../hooks/useSession";
import { useApp } from "../app/AppProvider";
import { Kbd } from "../components/SettingsControls";
import { HOLD_KEY_LABELS } from "../types";

export default function HomePage() {

  const { dictation, error, settings, shown, toggleScratchpad } = useApp();
  const recording = dictation.active;
  const phase = dictation.snapshot?.phase;
  const preparing = phase === "starting";
  const finishing = phase === "transcribing" || phase === "inserting";
  const toggle = () => toggleScratchpad();

  return (
    <main className="flex h-full min-h-0 flex-col overflow-hidden">
      <section className="flex min-h-0 flex-1 flex-col items-center justify-center gap-8 overflow-y-auto px-8 py-10">
        <div className="relative grid place-items-center">
          {recording && <RecordingLevel />}
          <button
            type="button"
            aria-label={recording ? "Stop recording" : "Start recording"}
            aria-pressed={recording}
            disabled={dictation.ready === false || preparing || finishing}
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
              phase === "inserting" ? (
                dictation.snapshot.delivery.retryCountdown ? (
                  "Focus the receiving app — inserting in 3 seconds…"
                ) : (
                  "Inserting…"
                )
              ) : (
                "Transcribing…"
              )
            ) : recording ? (
              "Listening…"
            ) : (
              <>
                Hold <Kbd size="lg">{HOLD_KEY_LABELS[settings.holdKey]}</Kbd> to
                dictate
              </>
            )}
          </h1>
          <p className="mx-auto mt-2 max-w-md text-sm leading-6 text-muted">
            {preparing
              ? "The speech model is loading into memory. This only happens once per session."
              : finishing
                ? phase === "inserting"
                  ? "Inserting the completed transcript."
                  : "Turning what you said into text."
                : recording
                  ? "Speak freely. Click the microphone again to stop."
                  : "Speak, then release — Swaraq types the text into whatever window you are in."}
          </p>
        </div>

        {(preparing || finishing) && (
          <button
            type="button"
            onClick={() => void dictation.cancel()}
            className="rounded-md px-3 py-1.5 text-sm text-muted hover:bg-raised"
          >
            Cancel
          </button>
        )}

        {shown && (
          <p
            aria-live="polite"
            className="max-h-32 max-w-xl overflow-y-auto text-center text-base leading-7 whitespace-pre-wrap text-muted"
          >
            {shown}
          </p>
        )}
      </section>

      {dictation.lastTranscript && (
        <div className="flex flex-wrap justify-center gap-3 px-5 py-3">
          <button
            onClick={() => void dictation.copy()}
            className="rounded border border-line px-3 py-1"
          >
            Copy full text
          </button>
          {!dictation.snapshot.delivery.uncertain &&
            dictation.snapshot.mode === "dictation" &&
            Array.from(dictation.lastTranscript).length >
              dictation.snapshot.delivery.emittedChars &&
            ["error", "cancelled", "completed"].includes(
              dictation.snapshot.phase,
            ) && (
              <>
                <button
                  onClick={() => void dictation.copy(true)}
                  className="rounded border border-line px-3 py-1"
                >
                  Copy remaining text
                </button>
                <button
                  onClick={() => void dictation.retry()}
                  className="rounded border border-line px-3 py-1"
                >
                  Retry remaining text in 3 seconds
                </button>
              </>
            )}
          {dictation.snapshot.delivery.uncertain && (
            <p>
              Some text may already be in the receiving app. Review it before
              pasting; automatic retry is unavailable.
            </p>
          )}
        </div>
      )}
      {dictation.snapshot.deliveryFallback && (
        <p role="status" className="px-5 py-3 text-sm text-muted">
          {dictation.snapshot.deliveryFallback.message}
        </p>
      )}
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

function RecordingLevel() {
  const level = useAudioLevel();
  return (
    <span
      aria-hidden="true"
      className="absolute size-32 rounded-full bg-primary/15 transition-transform duration-75"
      style={{ transform: `scale(${1 + Math.min(level * 3, 0.8)})` }}
    />
  );
}
