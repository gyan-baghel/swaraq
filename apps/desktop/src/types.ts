export type RecordingStatus =
  | "idle"
  | "requesting-permission"
  | "recording"
  | "paused"
  | "processing"
  | "complete"
  | "error";

export interface AppSettings {
  /** Model id from the backend catalog, e.g. `nemotron-en-int8`. */
  model: string;
  /** Locale tag (`en-US`) or `auto`. Only multilingual models honour it. */
  language: string;
  microphoneId: string;
  autoCopy: boolean;
  confirmDiscard: boolean;
  /** How dictated text reaches the focused app: paste the clipboard, or type it. */
  insertMethod: "paste" | "type";
  /** Show the floating panel while dictating. */
  showHud: boolean;
}

/** One entry in the downloadable model catalog, as reported by Rust. */
export interface ModelInfo {
  id: string;
  label: string;
  detail: string;
  bytes: number;
  multilingual: boolean;
  installed: boolean;
  isDefault: boolean;
  /**
   * Whether the model can drive live dictation. Only the Nemotron checkpoints
   * are cache-aware streaming models; TDT and Unified decode a finished
   * utterance in one pass and cannot emit partials.
   */
  streaming: boolean;
}

export type DownloadProgress =
  | { event: "started"; total: number }
  | { event: "progress"; received: number; total: number }
  | { event: "done" }
  | { event: "failed"; message: string };

export const DEFAULT_SETTINGS: AppSettings = {
  model: "nemotron-en-int8",
  language: "auto",
  microphoneId: "default",
  autoCopy: false,
  confirmDiscard: true,
  insertMethod: "type",
  showHud: true,
};
