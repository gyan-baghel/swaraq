import { useCallback, useState } from "react";
import {
  dictationStart,
  dictationStop,
  dictationCancel,
  dictationCopy,
  retryInsertion,
} from "../services/dictation";
import { sessionStore, useSession } from "./useSession";
import { storageMessage } from "../services/storage";

/** Intent-only adapter. Backend workers continue independently of this hook. */
export function useDictation(settingsReady = true) {
  const { snapshot, ready, error: connectionError } = useSession();
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const run = useCallback(async (operation: () => Promise<unknown>) => {
    setError(null);
    try {
      await operation();
    } catch (cause) {
      setError(storageMessage(cause));
    }
  }, []);
  const toggle = useCallback(
    async (options: { insert?: boolean; hud?: boolean } = {}) => {
      if (!settingsReady || !sessionStore.get().ready || pending) return;
      setPending(true);
      await run(async () => {
        const current = sessionStore.get().snapshot;
        const next =
          ["starting", "listening", "transcribing", "inserting"].includes(
            current.phase,
          ) && current.sessionId
            ? await dictationStop(current.sessionId)
            : await dictationStart(
                crypto.randomUUID(),
                options.insert === false ? "scratchpad" : "dictation",
              );
        sessionStore.accept(next);
      });
      setPending(false);
    },
    [settingsReady, pending, run],
  );
  const cancel = useCallback(
    () =>
      run(async () => {
        const id = sessionStore.get().snapshot.sessionId;
        if (id) sessionStore.accept(await dictationCancel(id));
      }),
    [run],
  );
  const copy = useCallback(
    (remaining = false) =>
      run(async () => {
        const id = sessionStore.get().snapshot.sessionId;
        if (id) await dictationCopy(id, remaining);
      }),
    [run],
  );
  const retry = useCallback(
    () =>
      run(async () => {
        const id = sessionStore.get().snapshot.sessionId;
        if (id) sessionStore.accept(await retryInsertion(id));
      }),
    [run],
  );
  return {
    snapshot,
    ready: ready && settingsReady && !pending,
    active: snapshot.phase === "listening",
    lastTranscript: snapshot.finalText ?? "",
    error:
      error ??
      connectionError ??
      snapshot.error?.message ??
      snapshot.history.error?.message ??
      null,
    toggle,
    cancel,
    copy,
    retry,
  };
}
