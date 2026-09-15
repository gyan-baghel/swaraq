import { useSyncExternalStore } from "react";
import {
  dictationSnapshot,
  onDictationState,
  onDictationAudioLevel,
} from "../services/dictation";
import { createSessionStore } from "../lib/sessionStore";

export const sessionStore = createSessionStore({
  snapshot: dictationSnapshot,
  state: onDictationState,
  audio: (callback) =>
    onDictationAudioLevel((level) => {

      callback(level);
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
