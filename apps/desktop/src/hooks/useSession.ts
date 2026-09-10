import { useSyncExternalStore } from "react";
import { listen } from "@tauri-apps/api/event";
import { dictationSnapshot } from "../services/insertion";
import { createSessionStore } from "../lib/sessionStore";
import { diagnostics } from "../lib/diagnostics";
import type { SessionSnapshot, AudioLevel } from "../types/dictation";

export const sessionStore = createSessionStore({
  snapshot: dictationSnapshot,
  state: (callback) =>
    listen<SessionSnapshot>("dictation-state", (event) =>
      callback(event.payload),
    ),
  audio: (callback) =>
    listen<AudioLevel>("dictation-audio-level", (event) => {
      diagnostics.count("event.audio");
      callback(event.payload);
    }),
});
export function useSession() {
  return useSyncExternalStore(sessionStore.subscribe, sessionStore.get);
}
export function useAudioLevel() {
  return useSyncExternalStore(
    sessionStore.subscribeLevel,
    sessionStore.getLevel,
  );
}
