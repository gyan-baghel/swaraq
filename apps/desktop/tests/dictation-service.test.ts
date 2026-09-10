import { beforeEach, describe, expect, it, vi } from "vitest";
import { listen, type Event } from "@tauri-apps/api/event";
import {
  onDictationState,
  onDictationAudioLevel,
  onDictationPress,
  onDictationRelease,
} from "../src/services/dictation";
import { IDLE_SESSION } from "../src/types/dictation";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

beforeEach(() => vi.resetAllMocks());

const subscriptions = [
  {
    subscribe: onDictationState,
    event: "dictation-state",
    payload: IDLE_SESSION,
  },
  {
    subscribe: onDictationAudioLevel,
    event: "dictation-audio-level",
    payload: { sessionId: "session-1", sequence: 2, level: 0.4 },
  },
  { subscribe: onDictationPress, event: "dictation-press", payload: undefined },
  {
    subscribe: onDictationRelease,
    event: "dictation-release",
    payload: undefined,
  },
];

describe("dictation event transport", () => {
  it.each(subscriptions)(
    "delivers $event and returns native cleanup",
    async ({ subscribe, event, payload }) => {
      const off = vi.fn();
      vi.mocked(listen).mockResolvedValue(off);
      const callback = vi.fn();
      const unsubscribe = await subscribe(callback);
      expect(listen).toHaveBeenCalledTimes(1);
      const [name, handler] = vi.mocked(listen).mock.calls[0];
      expect(name).toBe(event);
      handler({ event, id: 1, payload } as Event<unknown>);
      expect(callback).toHaveBeenCalledTimes(1);
      if (payload === undefined) expect(callback).toHaveBeenCalledWith();
      else expect(callback).toHaveBeenCalledWith(payload);
      expect(unsubscribe).toBe(off);
      unsubscribe();
      expect(off).toHaveBeenCalledTimes(1);
    },
  );

  it.each(subscriptions)(
    "propagates $event registration failures",
    async ({ subscribe }) => {
      const error = new Error("Native event registration unavailable");
      vi.mocked(listen).mockRejectedValue(error);
      const callback = vi.fn();
      await expect(subscribe(callback)).rejects.toBe(error);
      expect(callback).not.toHaveBeenCalled();
    },
  );
});
