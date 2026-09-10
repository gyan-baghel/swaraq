import {
  IDLE_SESSION,
  newerSnapshot,
  type SessionSnapshot,
  type AudioLevel,
} from "../types/dictation";

type Unlisten = () => void;
export interface SessionTransport {
  state(callback: (state: SessionSnapshot) => void): Promise<Unlisten>;
  audio(callback: (level: AudioLevel) => void): Promise<Unlisten>;
  snapshot(): Promise<SessionSnapshot>;
}

/** One subscription pair per webview; audio never notifies state subscribers. */
export function createSessionStore(transport: SessionTransport) {
  let value = {
    snapshot: IDLE_SESSION,
    ready: false,
    error: null as string | null,
  };
  let level = 0;
  let sequence = 0;
  let generation = 0;
  let refs = 0;
  let disposers: Unlisten[] = [];
  const states = new Set<() => void>();
  const levels = new Set<() => void>();
  const notify = (listeners: Set<() => void>) =>
    listeners.forEach((listener) => listener());
  const accept = (next: SessionSnapshot) => {
    const snapshot = newerSnapshot(value.snapshot, next);
    if (snapshot === value.snapshot) return;
    if (
      snapshot.sessionId !== value.snapshot.sessionId ||
      snapshot.phase !== "listening"
    ) {
      sequence = 0;
      if (level !== 0) {
        level = 0;
        notify(levels);
      }
    }
    value = { ...value, snapshot };
    notify(states);
  };
  const audio = (sample: AudioLevel) => {
    if (
      value.snapshot.phase !== "listening" ||
      sample.sessionId !== value.snapshot.sessionId ||
      sample.sequence <= sequence
    )
      return;
    if (!Number.isFinite(sample.level)) return;
    sequence = sample.sequence;
    const next = Math.max(0, Math.min(1, sample.level));
    if (next !== level) {
      level = next;
      notify(levels);
    }
  };
  async function connect() {
    const token = ++generation;
    const register = async (pending: Promise<Unlisten>) => {
      const dispose = await pending;
      if (token !== generation) dispose();
      else disposers.push(dispose);
    };
    try {
      await Promise.all([
        register(
          transport.state((snapshot) => {
            if (token === generation) accept(snapshot);
          }),
        ),
        register(
          transport.audio((sample) => {
            if (token === generation) audio(sample);
          }),
        ),
      ]);
      if (token !== generation) return;
      const snapshot = await transport.snapshot();
      if (token !== generation) return;
      accept(snapshot);
      value = { ...value, ready: true, error: null };
      notify(states);
    } catch (cause) {
      if (token !== generation) return;
      ++generation;
      disposers.splice(0).forEach((dispose) => dispose());
      value = { ...value, ready: false, error: String(cause) };
      notify(states);
    }
  }
  function subscribe(listeners: Set<() => void>, listener: () => void) {
    listeners.add(listener);
    if (++refs === 1) void connect();
    return () => {
      listeners.delete(listener);
      if (--refs === 0) {
        ++generation;
        disposers.splice(0).forEach((dispose) => dispose());
        value = { ...value, ready: false };
      }
    };
  }
  return {
    accept,
    get: () => value,
    getLevel: () => level,
    subscribe: (listener: () => void) => subscribe(states, listener),
    subscribeLevel: (listener: () => void) => subscribe(levels, listener),
  };
}
