import type {
  SessionSnapshot,
  SessionError,
  HistoryStatus,
} from "../types/dictation";
import { invoke } from "@tauri-apps/api/core";

/**
 * Mirrors `TextInsertionBackend` in `src-tauri/src/insertion/mod.rs`.
 *
 * Both tiers are represented, but check {@link Capabilities} before offering
 * the smart-editing ones: on GNOME Wayland they are genuinely unavailable, and
 * the backend reports that rather than failing at the point of use.
 */
export interface TextInsertionBackend {
  insert(text: string, method?: InsertMethod): Promise<void>;
  replaceSelection(text: string): Promise<void>;
  getSelectedText(): Promise<string | null>;
}

export type InsertMethod = "paste" | "type";

export interface Capabilities {
  insert: boolean;
  smartEditing: boolean;
  /** e.g. `linux-uinput`, for display and bug reports. */
  backend: string;
  /** True for backends that have never been verified on real hardware. */
  experimental: boolean;
  /** False where paste-vs-type is not a real choice (Linux types directly). */
  honoursInsertMethod: boolean;
  /** A one-time system grant is missing; offer to perform it. */
  setupRequired: boolean;
}

/** Why typing into other windows is or is not available (Linux). */
export interface InputAccessStatus {
  moduleLoaded: boolean;
  devicePresent: boolean;
  writable: boolean;
  /** At least one keyboard can be read, which hold-to-talk requires. */
  keyboardsReadable: boolean;
  layout: string | null;
  layoutSupported: boolean;
  ready: boolean;
  /** One sentence explaining the current state, written for the user. */
  detail: string;
}

export function inputAccessStatus(): Promise<InputAccessStatus | null> {
  return invoke<InputAccessStatus | null>("input_access_status");
}

/** Runs the one-time grant behind a single polkit prompt. */
export function grantInputAccess(): Promise<InputAccessStatus | null> {
  return invoke<InputAccessStatus | null>("grant_input_access");
}

/** The exact script the grant will run, so it can be shown before prompting. */
/** Whether Swaraq launches at login. */
export function autostartEnabled(): Promise<boolean> {
  return invoke<boolean>("autostart_enabled");
}

/** Returns the state actually in effect afterwards, not what was requested. */
export function setAutostart(enabled: boolean): Promise<boolean> {
  return invoke<boolean>("set_autostart", { enabled });
}

export function inputAccessScript(): Promise<string> {
  return invoke<string>("input_access_script");
}

export function insertionCapabilities(): Promise<Capabilities> {
  return invoke<Capabilities>("insertion_capabilities");
}

export const textInsertion: TextInsertionBackend = {
  insert(text, method: InsertMethod = "paste") {
    return invoke<void>("insert_text", { text, method });
  },
  replaceSelection(text) {
    return invoke<void>("replace_selection", { text });
  },
  getSelectedText() {
    return invoke<string | null>("selected_text");
  },
};

// --- dictation session ------------------------------------------------------

export function dictationStart(
  sessionId: string,
  mode: "dictation" | "scratchpad",
  model: string,
  language: string,
  device: string | null,
): Promise<SessionSnapshot> {
  return invoke("dictation_start", {
    sessionId,
    mode,
    modelId: model,
    language,
    device,
  });
}
export function dictationSnapshot(): Promise<SessionSnapshot> {
  return invoke("dictation_snapshot");
}

// Migration-only adapters: React still formats/inserts/saves the final result.
export function prepareResult(
  sessionId: string,
  text: string,
): Promise<SessionSnapshot> {
  return invoke("dictation_prepare_result", { sessionId, text });
}
export function reportInsertion(
  sessionId: string,
  error: SessionError | null,
): Promise<SessionSnapshot> {
  return invoke("dictation_report_insertion", { sessionId, error });
}
export function reportHistory(
  sessionId: string,
  status: HistoryStatus,
  error: SessionError | null = null,
): Promise<SessionSnapshot> {
  return invoke("dictation_report_history", { sessionId, status, error });
}

/** Microphone names reported by the native audio backend. */
export function audioDevices(): Promise<string[]> {
  return invoke<string[]>("audio_devices");
}

/** Stop transcription without claiming insertion success. */
export function dictationStop(sessionId: string): Promise<string> {
  return invoke("dictation_stop", { sessionId });
}
export function dictationCancel(sessionId: string): Promise<SessionSnapshot> {
  return invoke("dictation_cancel", { sessionId });
}

export function setHoldKey(
  key: "right-ctrl" | "right-alt" | "caps-lock",
): Promise<void> {
  return invoke<void>("set_hold_key", { key });
}

export function microphoneTestStart(device: string | null): Promise<void> {
  return invoke<void>("microphone_test_start", { device });
}
export function microphoneTestStop(): Promise<void> {
  return invoke<void>("microphone_test_stop");
}
