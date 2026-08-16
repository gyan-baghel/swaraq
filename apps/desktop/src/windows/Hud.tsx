import { listen } from "@tauri-apps/api/event";
import { Loader2, Mic } from "lucide-react";
import { useEffect, useState } from "react";

/**
 * The always-on-top dictation indicator.
 *
 * During normal dictation the main window is not focused — the user is in
 * their editor — so this is the only visible surface. It renders state pushed
 * from the main window rather than owning any of it; the microphone and the
 * session both live there.
 */
export interface HudState {
  phase: "listening" | "transcribing" | "inserted" | "error";
  /** Latest partial transcript. Revised as more context arrives. */
  text: string;
  /** 0..1 input envelope. */
  level: number;
  message?: string;
}

const BARS = 28;

export default function Hud() {
  const [state, setState] = useState<HudState>({
    phase: "listening",
    text: "",
    level: 0,
  });

  useEffect(() => {
    const pending = listen<HudState>("dictation-state", (event) =>
      setState(event.payload),
    );
    return () => {
      void pending.then((unlisten) => unlisten());
    };
  }, []);

  return (
    <div className="flex h-screen w-screen flex-col justify-between rounded-2xl border border-white/10 bg-black/90 p-4 text-white backdrop-blur-xl">
      <div className="flex items-center gap-3">
        {state.phase === "transcribing" ? (
          <Loader2 className="size-4 shrink-0 animate-spin text-white/70" />
        ) : (
          <Mic
            className={[
              "size-4 shrink-0",
              state.phase === "listening" ? "text-red-400" : "text-white/50",
            ].join(" ")}
          />
        )}

        {/* Level meter. Bars nearer the middle react to quieter speech, so the
            whole row moves rather than only the edges. */}
        <div aria-hidden className="flex h-6 flex-1 items-center gap-[3px]">
          {Array.from({ length: BARS }, (_, i) => {
            const distance = Math.abs(i - (BARS - 1) / 2) / ((BARS - 1) / 2);
            const reach = Math.max(0, state.level * 4 - distance * 0.9);
            return (
              <span
                key={i}
                className="flex-1 rounded-full bg-white/70 transition-[height] duration-75"
                style={{
                  height: `${Math.max(2, Math.min(reach, 1) * 22)}px`,
                  opacity: state.phase === "listening" ? 1 : 0.3,
                }}
              />
            );
          })}
        </div>

        <span className="shrink-0 text-[10px] tracking-wide text-white/40 uppercase">
          {state.phase === "listening" && "Listening"}
          {state.phase === "transcribing" && "Finishing"}
          {state.phase === "inserted" && "Inserted"}
          {state.phase === "error" && "Failed"}
        </span>
      </div>

      <p
        aria-live="polite"
        className={[
          "line-clamp-2 text-sm leading-snug",
          state.phase === "error" ? "text-red-400/90" : "text-white/85",
        ].join(" ")}
      >
        {state.message ?? state.text ?? ""}
        {!state.message && !state.text && (
          <span className="text-white/30">Speak now…</span>
        )}
      </p>
    </div>
  );
}
