import { useCallback, useEffect, useRef, useState } from "react";
import { storageMessage, type StorageSnapshot } from "../services/storage";

interface Transport<T> {
  snapshot(): Promise<StorageSnapshot<T>>;
  subscribe(
    callback: (snapshot: StorageSnapshot<T>) => void,
  ): Promise<() => void>;
}
/** Subscribe before hydration; delayed command replies cannot replace newer events. */
export function useStorage<T>(transport: Transport<T>, initial: T) {
  const [snapshot, setSnapshot] = useState<StorageSnapshot<T>>({
    value: initial,
    revision: -1,
    ready: false,
    persistence: "loading",
    error: null,
    warnings: [],
    appliedHoldKey: null,
    applicationError: null,
  });
  const [commandError, setCommandError] = useState<string | null>(null);
  const active = useRef(false);
  const accept = useCallback((next: StorageSnapshot<T>) => {
    if (active.current)
      setSnapshot((current) =>
        next.revision > current.revision ? next : current,
      );
    return next;
  }, []);
  const [connection, setConnection] = useState(0);
  useEffect(() => {
    active.current = true;
    let alive = true;
    let off: (() => void) | undefined;
    void (async () => {
      try {
        const unsubscribe = await transport.subscribe((value) => {
          if (alive) accept(value);
        });
        if (!alive) {
          unsubscribe();
          return;
        }
        off = unsubscribe;
        const value = await transport.snapshot();
        if (alive) {
          accept(value);
          setCommandError(null);
        }
      } catch (cause) {
        if (alive) setCommandError(storageMessage(cause));
      }
    })();
    return () => {
      alive = false;
      active.current = false;
      off?.();
    };
  }, [transport, accept, connection]);
  const perform = useCallback(
    async <S extends StorageSnapshot<T>>(
      operation: () => Promise<S>,
    ): Promise<S | null> => {
      try {
        const value = await operation();
        accept(value);
        if (active.current) setCommandError(null);
        return value;
      } catch (cause) {
        if (active.current) setCommandError(storageMessage(cause));
        return null;
      }
    },
    [accept],
  );
  return {
    snapshot,
    perform,
    reconnect: () => setConnection((value) => value + 1),
    error:
      commandError ??
      snapshot.error?.message ??
      snapshot.applicationError?.message ??
      null,
  };
}
