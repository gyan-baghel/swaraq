import { listen } from "@tauri-apps/api/event";
import { Mic, Square } from "lucide-react";
import { useEffect, useState } from "react";
import { microphoneTestStart, microphoneTestStop } from "../services/insertion";
import { SettingsButton } from "./SettingsControls";

export default function MicrophoneTest({ device }: { device: string }) {
  const [active, setActive] = useState(false);
  const [level, setLevel] = useState(0);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    if (!active) return;
    const unlisten = listen<number>("microphone-test-level", (event) =>
      setLevel(Math.min(1, event.payload * 4)),
    );
    const timer = window.setTimeout(() => {
      void microphoneTestStop();
      setActive(false);
    }, 10_000);
    return () => {
      window.clearTimeout(timer);
      void unlisten.then((off) => off());
      void microphoneTestStop();
    };
  }, [active]);
  const toggle = async () => {
    setProblem(null);
    if (active) {
      await microphoneTestStop();
      setActive(false);
      setLevel(0);
      return;
    }
    try {
      await microphoneTestStart(device === "default" ? null : device);
      setActive(true);
    } catch (cause) {
      setProblem(cause instanceof Error ? cause.message : String(cause));
    }
  };
  return (
    <div className="px-4 py-3">
      <div className="flex flex-wrap items-center gap-3">
        <SettingsButton
          icon={active ? Square : Mic}
          label={active ? "Stop test" : "Test microphone"}
          onClick={() => void toggle()}
        />
        <div
          role="meter"
          aria-label="Microphone input level"
          aria-valuenow={Math.round(level * 100)}
          aria-valuemin={0}
          aria-valuemax={100}
          className="h-2 min-w-32 flex-1 overflow-hidden rounded-full bg-line"
        >
          <div
            className={[
              "h-full rounded-full transition-[width] duration-75",
              active ? "bg-success" : "bg-line-strong",
            ].join(" ")}
            style={{ width: `${Math.round(level * 100)}%` }}
          />
        </div>
      </div>
      {problem && (
        <p role="alert" className="mt-2 text-xs text-danger">
          {problem}
        </p>
      )}
      <p className="mt-2 text-xs leading-5 text-muted">
        Speak and watch the meter move. The test stops after 10 seconds, and the
        audio is never saved.
      </p>
    </div>
  );
}
