import { describe, expect, it } from "vitest";
import {
  CHUNK_SAMPLES,
  CHUNK_SECONDS,
  concatSamples,
  TARGET_SAMPLE_RATE,
} from "./services/audioRecorder";
import { PCM_PROCESSOR_NAME, PCM_WORKLET_SOURCE } from "./services/pcmWorklet";
import { sanitizeSettings } from "./hooks/useSettings";
import { formatBytes } from "./services/transcription";
import { DEFAULT_SETTINGS } from "./types";

describe("default application settings", () => {
  it("starts with a practical local transcription configuration", () => {
    expect(DEFAULT_SETTINGS).toMatchObject({
      model: "nemotron-en-int8",
      language: "auto",
      microphoneId: "default",
      confirmDiscard: true,
    });
  });

  it("does not copy to the clipboard until asked", () => {
    expect(DEFAULT_SETTINGS.autoCopy).toBe(false);
  });
});

describe("audio capture", () => {
  it("captures at the 16 kHz the speech models require", () => {
    expect(TARGET_SAMPLE_RATE).toBe(16_000);
  });

  it("joins render quanta in order", () => {
    const joined = concatSamples([
      new Float32Array([0, 0.1]),
      new Float32Array([0.2]),
      new Float32Array([0.3, 0.4]),
    ]);
    expect(Array.from(joined)).toEqual(
      [0, 0.1, 0.2, 0.3, 0.4].map((n) => Math.fround(n)),
    );
  });

  it("returns an empty buffer when nothing was captured", () => {
    expect(concatSamples([])).toHaveLength(0);
  });

  it("registers the processor name the recorder instantiates", () => {
    expect(PCM_WORKLET_SOURCE).toContain(
      `registerProcessor(${JSON.stringify(PCM_PROCESSOR_NAME)}`,
    );
  });
});

describe("download sizes", () => {
  it("switches to gigabytes for the full-precision models", () => {
    expect(formatBytes(891_800_000)).toBe("892 MB");
    expect(formatBytes(2_594_600_000)).toBe("2.6 GB");
  });
});

describe("settings migration", () => {
  it("drops fields from the retired Whisper-era schema", () => {
    const legacy = {
      model: "small",
      language: "auto",
      microphoneId: "default",
      autoCopy: false,
      confirmDiscard: true,
      punctuation: true,
      wordTimestamps: true,
      recordingQuality: "standard",
    };
    const clean = sanitizeSettings(legacy);
    expect(clean).not.toHaveProperty("punctuation");
    expect(clean).not.toHaveProperty("recordingQuality");
    expect(clean).not.toHaveProperty("wordTimestamps");
  });

  it("keeps values whose type still matches and ignores ones that do not", () => {
    expect(sanitizeSettings({ autoCopy: true, confirmDiscard: "yes" })).toEqual(
      { autoCopy: true },
    );
  });

  it("tolerates a missing or malformed store", () => {
    expect(sanitizeSettings(null)).toEqual({});
    expect(sanitizeSettings("nonsense")).toEqual({});
  });
});

describe("streaming chunk size", () => {
  it("batches render quanta into a useful decode window", () => {
    // 128-frame quanta are ~8 ms; invoking across IPC that often would be
    // dominated by overhead.
    expect(CHUNK_SAMPLES).toBe(8000);
    expect(CHUNK_SAMPLES / TARGET_SAMPLE_RATE).toBe(CHUNK_SECONDS);
  });

  it("is short enough that partials feel live", () => {
    expect(CHUNK_SECONDS).toBeLessThanOrEqual(1);
  });
});

describe("dictation settings", () => {
  it("defaults to typing, which never touches the clipboard", () => {
    expect(DEFAULT_SETTINGS.insertMethod).toBe("type");
  });

  it("survives migration from a store predating dictation", () => {
    const clean = sanitizeSettings({
      model: "nemotron-en-int8",
      autoCopy: true,
    });
    expect(clean).not.toHaveProperty("insertMethod");
    // The caller merges over DEFAULT_SETTINGS, so the default fills the gap.
    expect({ ...DEFAULT_SETTINGS, ...clean }.insertMethod).toBe("type");
  });
});
