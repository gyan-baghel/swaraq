export type RecordingStatus =
  | "idle"
  | "requesting-permission"
  | "recording"
  | "paused"
  | "processing"
  | "complete"
  | "error";

export interface AppSettings {
  deliveryMode: "final-on-stop" | "live-phrases";
  /** Model id from the backend catalog, e.g. `nemotron-en-int8`. */
  model: string;
  /** Locale tag (`en-US`) or `auto`. Only multilingual models honour it. */
  language: string;
  microphoneId: string;
  confirmDiscard: boolean;
  /** How dictated text reaches the focused app: paste the clipboard, or type it. */
  insertMethod: "paste" | "type";
  /** Show the floating panel while dictating. */
  showHud: boolean;
  outputFormatting: "verbatim" | "sentence";
  customVocabulary: VocabularyEntry[];
  holdKey: "right-ctrl" | "right-alt" | "caps-lock";
  historyEnabled: boolean;
  historyRetentionDays: 7 | 30 | 90 | null;
}

/** Hold-to-talk keys, as they are printed on the keyboard. */
export const HOLD_KEY_LABELS: Record<AppSettings["holdKey"], string> = {
  "right-ctrl": "Right Ctrl",
  "right-alt": "Right Alt",
  "caps-lock": "Caps Lock",
};

export interface VocabularyEntry {
  id: string;
  source: string;
  replacement: string;
}

export interface HistoryEntry {
  outcome?:
    | "inserted"
    | "insertion-failed"
    | "failed"
    | "scratchpad-ready"
    | "cancelled"
    | "no-speech"
    | null;
  id: string;
  text: string;
  createdAt: string;
  modelId: string;
  language: string;
}

/** One entry in the downloadable model catalog, as reported by Rust. */
export interface ModelLicense {
  provider: string;
  name: string;
  url: string;
}

export interface ModelInfo {
  id: string;
  label: string;
  detail: string;
  bytes: number;
  multilingual: boolean;
  /** Who provides the weights and under what terms; shown before download. */
  license: ModelLicense;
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
  deliveryMode: "final-on-stop",
  model: "nemotron-en-int8",
  language: "auto",
  microphoneId: "default",
  confirmDiscard: true,
  insertMethod: "type",
  showHud: true,
  outputFormatting: "verbatim",
  customVocabulary: [],
  holdKey: "right-ctrl",
  historyEnabled: false,
  historyRetentionDays: 30,
};
