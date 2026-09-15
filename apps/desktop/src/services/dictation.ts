import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { SessionSnapshot, AudioLevel } from "../types/dictation";

// Transport only: Rust owns the authoritative snapshot; consumers own subscriptions.
export function dictationStart(
  sessionId: string,
  mode: "dictation" | "scratchpad",
): Promise<SessionSnapshot> {
  return invoke("dictation_start", { sessionId, mode });
}
export function dictationSnapshot(): Promise<SessionSnapshot> {
  return invoke("dictation_snapshot");
}
export function dictationStop(sessionId: string): Promise<SessionSnapshot> {
  return invoke("dictation_stop", { sessionId });
}
export function dictationCancel(sessionId: string): Promise<SessionSnapshot> {
  return invoke("dictation_cancel", { sessionId });
}
export function dictationCopy(
  sessionId: string,
  remaining: boolean,
): Promise<void> {
  return invoke("dictation_copy", { sessionId, remaining });
}
export function retryInsertion(sessionId: string): Promise<SessionSnapshot> {
  return invoke("dictation_retry_insertion", { sessionId });
}
export function liveCapability(): Promise<{
  available: boolean;
  code: string;
  reason: string;
}> {
  return invoke("dictation_live_capability");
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
