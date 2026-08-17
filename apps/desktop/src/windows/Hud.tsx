import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";

/**
 * The always-on-top dictation indicator.
 *
 * During normal dictation the main window is not focused — the user is in
 * their editor — so this is the only visible surface. It renders state pushed
 * from the main window rather than owning any of it; the microphone and the
 * session both live there.
 *
 * Deliberately wordless. This floats over whatever the user is actually
 * working in, so it has to answer one question — "is it hearing me?" — without
 * asking to be read. Phase is carried by colour and motion; the transcript
 * itself belongs in the app window, not on top of the user's document.
 */
export interface HudState {
  phase: "listening" | "transcribing" | "inserted" | "error";
  /** Latest partial transcript. Shown in the main window, not here. */
  text: string;
  /** 0..1 input envelope. */
  level: number;
  message?: string;
}

const BARS = 20;

/** Bar colour per phase. Motion does the rest. */
const TINT = {
  listening: "bg-accent",
  transcribing: "bg-subtle",
  inserted: "bg-success",
  error: "bg-danger",
} as const;

function resolveDark() {
  const stored = localStorage.getItem("swaraq-appearance");
  if (stored === "dark") return true;
  if (stored === "light") return false;
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

export default function Hud() {
  const [state, setState] = useState<HudState>({
    phase: "listening",
    text: "",
    level: 0,
  });
  const [dark, setDark] = useState(resolveDark);

  useEffect(() => {
    // Re-read on every push: the panel is shown far more often than the
    // appearance changes, so a state event is a reliable moment to resync.
    const pending = listen<HudState>("dictation-state", (event) => {
      setState(event.payload);
      setDark(resolveDark());
    });
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const sync = () => setDark(resolveDark());
    media.addEventListener("change", sync);
    return () => {
      void pending.then((unlisten) => unlisten());
      media.removeEventListener("change", sync);
    };
  }, []);

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  const listening = state.phase === "listening";
  const working = state.phase === "transcribing";

  return (
    <div
      className={`${dark ? "dark" : ""} flex h-screen w-screen items-center justify-center p-1 font-sans`}
    >
      <div
        role="status"
        aria-label={
          { listening: "Listening", transcribing: "Transcribing", inserted: "Inserted", error: "Dictation failed" }[
            state.phase
          ]
        }
        className="flex h-full w-full items-center justify-center gap-[2px] rounded-full border border-line bg-surface px-3 shadow-[0_6px_18px_-6px_rgb(0_0_0_/_0.45)]"
      >
        {Array.from({ length: BARS }, (_, index) => {
          // Bars nearer the middle react to quieter speech, so the whole row
          // moves rather than only the edges.
          const distance = Math.abs(index - (BARS - 1) / 2) / ((BARS - 1) / 2);
          const reach = Math.max(0, state.level * 4 - distance * 0.9);
          const height = listening ? Math.max(2, Math.min(reach, 1) * 16) : 2;
          return (
            <span
              key={index}
              aria-hidden="true"
              className={`w-[2px] flex-1 rounded-full transition-[height] duration-75 ${TINT[state.phase]} ${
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
