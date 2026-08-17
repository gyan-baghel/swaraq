import { listen } from "@tauri-apps/api/event";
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
  textInsertion,
} from "../services/insertion";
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
  onTranscript?: (text: string) => void,
) {
  const [active, setActive] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [lastTranscript, setLastTranscript] = useState("");

  // Read inside callbacks that outlive a render, so the global hotkey never
  // acts on a stale model or language.
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const activeRef = useRef(false);
  const busyRef = useRef(false);
  const optionsRef = useRef<DictationOptions>({ insert: true, hud: true });

  const showHud = useCallback(async (visible: boolean) => {
    const hud = await Window.getByLabel("hud");
    if (!hud) return;
    if (visible && settingsRef.current.showHud !== false) {
      await positionHud(hud);
      // The panel floats over whatever the user is working in and has nothing
      // to click, so let the cursor straight through it. Without this it can
      // swallow a click or interrupt a drag that happens to land on the pill.
      await hud.setIgnoreCursorEvents(true).catch(() => undefined);
      await hud.show();
    } else {
      await hud.hide();
    }
  }, []);

  const start = useCallback(
    async (options: DictationOptions) => {
      const { model, language, microphoneId } = settingsRef.current;
      optionsRef.current = options;
      setError(null);
      await dictationStart(
        model,
        language,
        microphoneId === "default" ? null : microphoneId,
      );
      activeRef.current = true;
      setActive(true);
      if (options.hud !== false) await showHud(true);
    },
    [showHud],
  );

  const stop = useCallback(async () => {
    activeRef.current = false;
    setActive(false);
    const options = optionsRef.current;
    try {
      const raw = await dictationStop(false, settingsRef.current.insertMethod);
      const text = formatTranscript(raw, settingsRef.current);
      if (options.insert !== false && text)
        await textInsertion.insert(text, settingsRef.current.insertMethod);
      setLastTranscript(text);
      onTranscript?.(text);
      return text;
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      setError(message);
      throw cause;
    } finally {
      if (options.hud !== false) {
        // Leave the result on screen briefly rather than snapping away.
        setTimeout(() => void showHud(false), 900);
      }
    }
  }, [onTranscript, showHud]);

  /**
   * Run one session transition, with the guard and recovery both paths need.
   *
   * The busy flag matters more with a held key than it did with a toggle: key
   * repeat and fast tapping can both deliver a second event while the first
   * transition is still in flight.
   */
  const run = useCallback(
    async (action: () => Promise<unknown>) => {
      if (busyRef.current) return;
      busyRef.current = true;
      try {
        await action();
      } catch (cause) {
        const message = cause instanceof Error ? cause.message : String(cause);
        setError(message);
        activeRef.current = false;
        setActive(false);
        await dictationCancel().catch(() => undefined);
        await showHud(false);
      } finally {
        busyRef.current = false;
      }
    },
    [showHud],
  );

  /** Click-toggle for the in-app button; the hotkey uses press/release. */
  const toggle = useCallback(
    (options: DictationOptions = { insert: true, hud: true }) =>
      run(() => (activeRef.current ? stop() : start(options))),
    [run, start, stop],
  );

  // Hold-to-talk. Rust watches the keyboard directly and reports the hold key
  // going down and up as separate events, so the utterance ends when the user
  // lets go rather than when a silence timer guesses they have finished.
  useEffect(() => {
    const pressed = listen("dictation-press", () => {
      if (!activeRef.current && !busyRef.current) {
        void run(() => start({ insert: true, hud: true }));
      }
    });
    const released = listen("dictation-release", () => {
      if (activeRef.current && !busyRef.current) {
        void run(stop);
      }
    });
    return () => {
      void pressed.then((unlisten) => unlisten());
      void released.then((unlisten) => unlisten());
    };
  }, [run, start, stop]);

  return { active, error, lastTranscript, toggle };
}
