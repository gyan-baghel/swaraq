export type View = "record" | "settings";
export type RecordingStatus =
  | "idle"
  | "requesting-permission"
  | "recording"
  | "paused"
  | "processing"
  | "complete"
  | "error";

export interface AppSettings {
  model: "tiny" | "base" | "small" | "medium" | "large-v3";
  language: string;
  punctuation: boolean;
  wordTimestamps: boolean;
  microphoneId: string;
  recordingQuality: "compact" | "standard" | "high";
  autoCopy: boolean;
  confirmDiscard: boolean;
}

export interface AudioResult {
  blob: Blob;
  url: string;
  mimeType: string;
}

export const DEFAULT_SETTINGS: AppSettings = {
  model: "small",
  language: "auto",
  punctuation: true,
  wordTimestamps: true,
  microphoneId: "default",
  recordingQuality: "standard",
  autoCopy: false,
  confirmDiscard: true,
};
