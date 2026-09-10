import { useSession, useAudioLevel } from "../hooks/useSession";
import { useDiagnosticRender } from "../lib/diagnostics";
import { useEffect, useState } from "react";

/** Passive dictation indicator. Rust owns the shared session snapshot. */
const BARS = 20;

/** Bar colour per phase. Motion does the rest. */
const TINT = {
  idle: "bg-subtle",
  starting: "bg-subtle",
  listening: "bg-accent",
  transcribing: "bg-subtle",
  inserting: "bg-subtle",
  completed: "bg-success",
  cancelled: "bg-subtle",
  error: "bg-danger",
} as const;

function resolveDark() {
  const stored = localStorage.getItem("swaraq-appearance");
  if (stored === "dark") return true;
  if (stored === "light") return false;
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

export default function Hud() {
  useDiagnosticRender("render.hud");
  const { snapshot: state } = useSession();
  const level = useAudioLevel();
  const [dark, setDark] = useState(resolveDark);
  useEffect(() => {
    setDark(resolveDark());
  }, [state.revision]);
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const sync = () => setDark(resolveDark());
    media.addEventListener("change", sync);
    return () => media.removeEventListener("change", sync);
  }, []);

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  const listening = state.phase === "listening";
  const working = ["starting", "transcribing", "inserting"].includes(
    state.phase,
  );

  return (
    <div
      className={`${dark ? "dark" : ""} flex h-screen w-screen items-center justify-center p-1 font-sans`}
    >
      <div
        role="status"
        aria-label={
          state.outcome === "no-speech"
            ? "No speech detected"
            : {
                idle: "Ready",
                starting: "Preparing",
                listening: "Listening",
                transcribing: "Transcribing",
                inserting: "Inserting",
                completed:
                  state.outcome === "inserted"
                    ? "Inserted"
                    : "Transcript ready",
                cancelled: "Cancelled",
                error: "Dictation failed",
              }[state.phase]
        }
        className="flex h-full w-full items-center justify-center gap-[2px] rounded-full border border-line bg-surface px-3 shadow-[0_6px_18px_-6px_rgb(0_0_0_/_0.45)]"
      >
        {Array.from({ length: BARS }, (_, index) => {
          // Bars nearer the middle react to quieter speech, so the whole row
          // moves rather than only the edges.
          const distance = Math.abs(index - (BARS - 1) / 2) / ((BARS - 1) / 2);
          const reach = Math.max(0, level * 4 - distance * 0.9);
          const height = listening ? Math.max(2, Math.min(reach, 1) * 16) : 2;
          return (
            <span
              key={index}
              aria-hidden="true"
              className={`w-[2px] flex-1 rounded-full transition-[height] duration-75 ${state.outcome === "no-speech" ? "bg-subtle" : TINT[state.phase]} ${
                working ? "hud-working" : ""
              }`}
              style={{
                height: `${height}px`,
                // A travelling shimmer while decoding: the row is flat, so the
                // only signal that something is still happening is the wave.
                animationDelay: working ? `${index * 0.05}s` : undefined,
              }}
            />
          );
        })}
      </div>
    </div>
  );
}
