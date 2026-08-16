import { describe, expect, it } from "vitest";
import { sanitizeSettings } from "./hooks/useSettings";
import { formatBytes } from "./services/transcription";
import { DEFAULT_SETTINGS } from "./types";

// Audio capture, resampling and endpointing moved into Rust, so their tests
// live in `src-tauri/src/audio/`. What is left here is the settings contract
// and the presentation helpers.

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

  it("defaults to typing, which never touches the clipboard", () => {
    // Pasting has to restore the previous clipboard afterwards, and that
    // restore races the target application's read.
    expect(DEFAULT_SETTINGS.insertMethod).toBe("type");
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
      {
        autoCopy: true,
      },
    );
  });

  it("tolerates a missing or malformed store", () => {
    expect(sanitizeSettings(null)).toEqual({});
    expect(sanitizeSettings("nonsense")).toEqual({});
  });

  it("fills in fields added after the store was written", () => {
    const clean = sanitizeSettings({
      model: "nemotron-en-int8",
      autoCopy: true,
    });
    expect(clean).not.toHaveProperty("insertMethod");
    expect({ ...DEFAULT_SETTINGS, ...clean }.insertMethod).toBe("type");
  });
});

describe("download sizes", () => {
  it("switches to gigabytes for the full-precision models", () => {
    expect(formatBytes(891_800_000)).toBe("892 MB");
    expect(formatBytes(2_594_600_000)).toBe("2.6 GB");
  });
});
