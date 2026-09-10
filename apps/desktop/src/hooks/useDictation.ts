import { diagnostics } from "../lib/diagnostics";
import {
  currentMonitor,
  PhysicalPosition,
  primaryMonitor,
  Window,
} from "@tauri-apps/api/window";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  dictationCancel,
  dictationStart,
  dictationStop,
  prepareResult,
  reportInsertion,
  reportHistory,
  onDictationPress,
  onDictationRelease,
} from "../services/dictation";
import { textInsertion } from "../services/insertion";
import { sessionStore, useSession } from "./useSession";
import type { HistoryStatus, SessionSnapshot } from "../types/dictation";
import type { AppSettings } from "../types";

/** Distance from the bottom of the screen, in physical pixels. */
const BOTTOM_MARGIN = 96;

/**
 * Park the HUD near the bottom of the screen, horizontally centred.
 *
 * `currentMonitor()` reports the monitor a window is *on*, and a window that
 * has never been shown is on none — it returns null. Bailing out then left the
 * window unpositioned, so the window manager placed it dead centre, right over
 * whatever the user was looking at. Fall back to the primary monitor, which
 * does not depend on the window being mapped.
 *
 * Positioning happens before `show()` so the panel appears where it belongs
 * rather than appearing centred and then jumping.
 */
async function positionHud(hud: Window) {
  const monitor = (await currentMonitor()) ?? (await primaryMonitor());
  if (!monitor) {
    console.warn("swaraq: no monitor reported; leaving the HUD where it is");
    return;
  }
  const size = await hud.outerSize();
  await hud.setPosition(
    new PhysicalPosition(
      Math.round(monitor.position.x + (monitor.size.width - size.width) / 2),
      Math.round(
        monitor.position.y + monitor.size.height - size.height - BOTTOM_MARGIN,
      ),
    ),
  );
}

export interface DictationOptions {
  /** False for the in-app scratchpad, which shows text instead of typing it. */
  insert?: boolean;
  /** Skip the HUD when the main window is already showing progress. */
  hud?: boolean;
}

/**
 * Runs a dictation session.
 *
 * Audio, transcription and the HUD's contents all live in Rust — this only
 * starts and stops sessions and manages the HUD window. Nothing here touches
 * the microphone, which is why the webview never asks for permission.
 */
export function formatTranscript(text: string, settings: AppSettings): string {
  let formatted = text.trim();
  if (settings.outputFormatting === "sentence" && formatted) {
    formatted = formatted.replace(/\s+/g, " ");
    formatted = formatted.replace(
      /^([^\p{L}]*)(\p{L})/u,
      (_, prefix: string, letter: string) =>
        prefix + letter.toLocaleUpperCase(),
    );
    if (!/[.!?…]$/.test(formatted)) formatted += ".";
  }
  for (const entry of settings.customVocabulary) {
    const phrase = entry.source.trim();
    if (!phrase) continue;
    const escaped = Array.from(phrase)
      .map((char) => ("\\^$.*+?()[]{}|".includes(char) ? "\\" + char : char))
      .join("");
    const pattern = new RegExp(
      "(^|[^\\p{L}\\p{N}])(" + escaped + ")(?=$|[^\\p{L}\\p{N}])",
      "giu",
    );
    formatted = formatted.replace(
      pattern,
      (_match, prefix: string) => prefix + entry.replacement,
    );
  }
  return formatted;
}
export function useDictation(
  settings: AppSettings,
  onTranscript?: (
    text: string,
    sessionId: string,
    settings: AppSettings,
    outcome?: import("../types").HistoryEntry["outcome"],
  ) => Promise<"saved" | "not-requested">,
  settingsReady = true,
) {
  const {
    snapshot,
    ready: sessionReady,
    error: subscriptionError,
  } = useSession();
  const ready = sessionReady && settingsReady;
  const [localError, setLocalError] = useState<string | null>(null);
  const [retained, setRetained] = useState("");
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const savedSettings = useRef(settings);
  const idRef = useRef<string | null>(snapshot.sessionId);
  const busy = useRef(false);
  const starting = useRef(false);
  const released = useRef(false);
  const cancelled = useRef<string | null>(null);
  const optionsRef = useRef<DictationOptions>({ insert: true, hud: true });
  const hideTimer = useRef<ReturnType<typeof setTimeout> | undefined>(
    undefined,
  );
  const windowQueue = useRef(Promise.resolve());
  const mounted = useRef(true);
  if (
    !busy.current &&
    snapshot.sessionId &&
    idRef.current !== snapshot.sessionId
  ) {
    idRef.current = snapshot.sessionId;
    optionsRef.current = {
      insert: snapshot.mode === "dictation",
      hud: snapshot.mode === "dictation",
    };
  }
  const accept = useCallback(
    (value: SessionSnapshot) => sessionStore.accept(value),
    [],
  );
  const message = (cause: unknown) =>
    cause instanceof Error ? cause.message : String(cause);
  const clearTimer = useCallback(() => {
    clearTimeout(hideTimer.current);
    hideTimer.current = undefined;
  }, []);

  // Each new operation is ordered after the old one. Identity is checked again
  // after obtaining the native window, so a slow lookup cannot hide a new HUD.
  const showHud = useCallback((visible: boolean, id: string) => {
    const operation = windowQueue.current.then(async () => {
      if (!mounted.current || idRef.current !== id) return;
      const hud = await Window.getByLabel("hud");
      if (!hud || !mounted.current || idRef.current !== id) return;
      if (visible && settingsRef.current.showHud) {
        await positionHud(hud);
        await hud.setIgnoreCursorEvents(true).catch(() => undefined);
        if (idRef.current === id && cancelled.current !== id) await hud.show();
      } else {
        await hud.hide();
      }
    });
    windowQueue.current = operation.catch(() => undefined);
    return operation;
  }, []);
  const dismiss = useCallback(
    (id: string) => {
      clearTimer();
      if (optionsRef.current.hud !== false)
        hideTimer.current = setTimeout(() => {
          void showHud(false, id).catch((cause) =>
            setLocalError(message(cause)),
          );
        }, 900);
    },
    [clearTimer, showHud],
  );

  const stop = useCallback(async () => {
    const id = idRef.current;
    if (!id) return;
    const selected = savedSettings.current;
    const raw = await diagnostics.measure("session.stop", () =>
      dictationStop(id),
    );
    if (cancelled.current === id) return;
    const text = formatTranscript(raw, selected);
    setRetained(text); // Survives a failed acknowledgement or insertion.
    accept(await prepareResult(id, text));
    if (cancelled.current === id) return;
    let acknowledgementError: unknown;
    let outcome: import("../types").HistoryEntry["outcome"] =
      "scratchpad-ready";
    if (optionsRef.current.insert !== false && text) {
      let error = null;
      try {
        await diagnostics.measure("insertion", () =>
          textInsertion.insert(text, selected.insertMethod),
        );
      } catch (cause) {
        error = { code: "insertion_failed", message: message(cause) };
        setLocalError(error.message);
      }
      outcome = error ? "insertion-failed" : "inserted";
      // Cancellation cannot undo keystrokes already handed to the OS.
      if (cancelled.current === id) {
        dismiss(id);
        return;
      }
      // An acknowledgement failure must never replay an insertion.
      try {
        accept(await reportInsertion(id, error));
      } catch (cause) {
        acknowledgementError = cause;
      }
    }
    if (text && onTranscript) {
      // Saving the transcript must not depend on a successful status report.
      try {
        accept(await reportHistory(id, "pending"));
      } catch (cause) {
        setLocalError(message(cause));
      }
      let status: HistoryStatus;
      let historyError = null;
      try {
        status = await onTranscript(text, id, selected, outcome);
      } catch (cause) {
        status = "failed";
        historyError = { code: "history_save_failed", message: message(cause) };
        // The history adapter owns the recoverable error and clears it on save retry.
      }
      try {
        accept(await reportHistory(id, status, historyError));
      } catch (cause) {
        setLocalError(message(cause));
      }
    }
    dismiss(id);
    if (acknowledgementError) throw acknowledgementError;
  }, [accept, dismiss, onTranscript]);

  const start = useCallback(
    async (options: DictationOptions) => {
      if (!settingsReady) throw new Error("Settings are not ready");
      clearTimer();
      setLocalError(null);
      setRetained("");
      const id = crypto.randomUUID();
      idRef.current = id;
      optionsRef.current = options;
      savedSettings.current = settingsRef.current;
      starting.current = true;
      released.current = false;
      cancelled.current = null;
      const { model, language, microphoneId } = savedSettings.current;
      try {
        accept(
          await diagnostics.measure("session.start", () =>
            dictationStart(
              id,
              options.insert === false ? "scratchpad" : "dictation",
              model,
              language,
              microphoneId === "default" ? null : microphoneId,
            ),
          ),
        );
        if (cancelled.current === id) {
          accept(await dictationCancel(id));
          return;
        }
        if (options.hud !== false) await showHud(true, id);
        if (released.current) await stop();
      } finally {
        starting.current = false;
      }
    },
    [accept, clearTimer, showHud, stop, settingsReady],
  );

  const run = useCallback(
    async (action: () => Promise<void>) => {
      if (busy.current || !sessionStore.get().ready) return;
      busy.current = true;
      try {
        await action();
      } catch (cause) {
        if (idRef.current && cancelled.current === idRef.current) return;
        setLocalError(message(cause));
        const id = idRef.current;
        // Backend errors already stop capture and retain their error phase.
        if (id) {
          const current = sessionStore.get().snapshot;
          if (
            ["starting", "listening", "transcribing"].includes(current.phase)
          ) {
            try {
              accept(await dictationCancel(id));
            } catch {
              /* Keep original error. */
            }
          }
          dismiss(id);
        }
      } finally {
        busy.current = false;
      }
    },
    [accept, dismiss],
  );

  const toggle = useCallback(
    (options: DictationOptions = { insert: true, hud: true }) =>
      run(() =>
        sessionStore.get().snapshot.phase === "listening"
          ? stop()
          : start(options),
      ),
    [run, start, stop],
  );
  const cancel = useCallback(async () => {
    const id = idRef.current;
    if (!id) return;
    cancelled.current = id;
    clearTimer();
    try {
      accept(await dictationCancel(id));
    } catch (cause) {
      setLocalError(message(cause));
    }
    await showHud(false, id).catch((cause) => setLocalError(message(cause)));
  }, [accept, clearTimer, showHud]);

  useEffect(() => {
    if (!ready) return;
    const pressed = onDictationPress(() => {
      const phase = sessionStore.get().snapshot.phase;
      if (["idle", "completed", "cancelled", "error"].includes(phase)) {
        void run(() => start({ insert: true, hud: true }));
      }
    });
    const release = onDictationRelease(() => {
      if (starting.current) {
        released.current = true;
        return;
      }
      if (sessionStore.get().snapshot.phase === "listening") void run(stop);
    });
    return () => {
      void pressed.then((off) => off());
      void release.then((off) => off());
    };
  }, [ready, run, start, stop]);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      clearTimer();
    };
  }, [clearTimer]);

  // A decoder can fail asynchronously without a stop command returning to this
  // hook. Terminal snapshots still need to dismiss the passive indicator.
  useEffect(() => {
    if (snapshot.sessionId && ["completed", "error"].includes(snapshot.phase)) {
      dismiss(snapshot.sessionId);
    }
  }, [snapshot.phase, snapshot.sessionId, dismiss]);

  return {
    snapshot,
    ready,
    active: snapshot.phase === "listening",
    error:
      [
        ...new Set(
          [
            localError,
            snapshot.error?.message,
            snapshot.history.error?.message,
            subscriptionError,
          ].filter(Boolean),
        ),
      ].join("; ") || null,
    lastTranscript: retained || snapshot.finalText || "",
    toggle,
    cancel,
  };
}
