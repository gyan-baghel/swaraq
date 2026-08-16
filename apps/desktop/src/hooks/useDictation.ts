import { emit } from "@tauri-apps/api/event";
import {
  currentMonitor,
  PhysicalPosition,
  Window,
} from "@tauri-apps/api/window";
import { useCallback, useEffect, useRef, useState } from "react";
import type { AudioRecorder } from "../services/audioRecorder";
import {
  dictationCancel,
  dictationPush,
  dictationStart,
  dictationStop,
} from "../services/insertion";
import type { AppSettings } from "../types";
import type { HudState } from "../windows/Hud";

/** Sit the HUD above the taskbar, horizontally centred. */
async function positionHud(hud: Window) {
  const monitor = await currentMonitor();
  if (!monitor) return;
  const size = await hud.outerSize();
  await hud.setPosition(
    new PhysicalPosition(
      Math.round(monitor.position.x + (monitor.size.width - size.width) / 2),
      Math.round(monitor.position.y + monitor.size.height - size.height - 120),
    ),
  );
}

/**
 * Drives a dictation session: stream audio to the model while the user speaks,
 * then insert the finished text wherever their cursor is.
 *
 * Shares the caller's recorder — there is only one microphone, and the in-app
 * scratchpad uses the same one.
 */
export function useDictation(
  recorder: React.RefObject<AudioRecorder>,
  settings: AppSettings,
) {
  const [active, setActive] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Read inside callbacks that outlive a render, so the hotkey never acts on a
  // stale model or language.
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  // `active` is captured by the event listener; a ref keeps toggle correct
  // without re-registering the listener on every state change.
  const activeRef = useRef(false);
  const busyRef = useRef(false);

  const pushHud = useCallback(async (state: HudState) => {
    await emit("dictation-state", state);
  }, []);

  const showHud = useCallback(async (visible: boolean) => {
    const hud = await Window.getByLabel("hud");
    if (!hud) return;
    if (visible) {
      await positionHud(hud);
      await hud.show();
    } else {
      await hud.hide();
    }
  }, []);

  const start = useCallback(async () => {
    const { model, language, microphoneId } = settingsRef.current;
    setError(null);
    await dictationStart(model, language);
    await recorder.current.requestPermission(microphoneId);

    let latest = "";
    await recorder.current.start({
      onLevel: (level) => {
        void pushHud({ phase: "listening", text: latest, level });
      },
      onChunk: (chunk) => {
        // Fire and forget: a slow decode must not stall audio capture. Chunks
        // are appended in order on the Rust side regardless of when they land.
        void dictationPush(chunk)
          .then((text) => {
            latest = text;
          })
          .catch(() => undefined);
      },
    });

    activeRef.current = true;
    setActive(true);
    await showHud(true);
    await pushHud({ phase: "listening", text: "", level: 0 });
  }, [pushHud, recorder, showHud]);

  const stop = useCallback(async () => {
    activeRef.current = false;
    setActive(false);

    // Flush the tail: an utterance rarely ends on a chunk boundary, and those
    // last few hundred milliseconds are usually the end of a word.
    const tail = recorder.current.takePending();
    recorder.current.stop();
    await pushHud({ phase: "transcribing", text: "", level: 0 });
    if (tail.length > 0) {
      await dictationPush(tail).catch(() => undefined);
    }

    try {
      const text = await dictationStop(true, settingsRef.current.insertMethod);
      await pushHud({
        phase: "inserted",
        text,
        level: 0,
        message: text ? undefined : "No speech detected",
      });
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      setError(message);
      await pushHud({ phase: "error", text: "", level: 0, message });
      // Leave the failure on screen long enough to read.
      await new Promise((resolve) => setTimeout(resolve, 2500));
    }
    await showHud(false);
  }, [pushHud, recorder, showHud]);

  const toggle = useCallback(async () => {
    // The hotkey can be hit twice in quick succession; without this the second
    // press would start a session while the first is still finalizing.
    if (busyRef.current) return;
    busyRef.current = true;
    try {
      if (activeRef.current) await stop();
      else await start();
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      setError(message);
      activeRef.current = false;
      setActive(false);
      recorder.current.dispose();
      await dictationCancel().catch(() => undefined);
      await pushHud({ phase: "error", text: "", level: 0, message });
      await new Promise((resolve) => setTimeout(resolve, 2500));
      await showHud(false);
    } finally {
      busyRef.current = false;
    }
  }, [pushHud, recorder, showHud, start, stop]);

  useEffect(() => {
    const pending = import("@tauri-apps/api/event").then(({ listen }) =>
      listen("dictation-toggle", () => void toggle()),
    );
    return () => {
      void pending.then((unlisten) => unlisten());
    };
  }, [toggle]);

  return { active, error, toggle };
}
