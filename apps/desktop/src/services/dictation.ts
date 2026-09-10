import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  SessionSnapshot,
  SessionError,
  HistoryStatus,
  AudioLevel,
} from "../types/dictation";

// Transport only: Rust owns the authoritative snapshot; consumers own subscriptions.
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

/** Stop transcription without claiming insertion success. */
export function dictationStop(sessionId: string): Promise<string> {
  return invoke("dictation_stop", { sessionId });
}
export function dictationCancel(sessionId: string): Promise<SessionSnapshot> {
  return invoke("dictation_cancel", { sessionId });
}

export function onDictationState(
  callback: (snapshot: SessionSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<SessionSnapshot>("dictation-state", (event) =>
    callback(event.payload),
  );
}

export function onDictationAudioLevel(
  callback: (level: AudioLevel) => void,
): Promise<UnlistenFn> {
  return listen<AudioLevel>("dictation-audio-level", (event) =>
    callback(event.payload),
  );
}

export function onDictationPress(callback: () => void): Promise<UnlistenFn> {
  return listen("dictation-press", () => callback());
}

export function onDictationRelease(callback: () => void): Promise<UnlistenFn> {
  return listen("dictation-release", () => callback());
}
