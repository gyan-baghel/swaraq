import { invoke } from "@tauri-apps/api/core";

/**
 * Mirrors `TextInsertionBackend` in `src-tauri/src/insertion/mod.rs`.
 *
 * Both tiers are represented, but check {@link Capabilities} before offering
 * the smart-editing ones: on GNOME Wayland they are genuinely unavailable, and
 * the backend reports that rather than failing at the point of use.
 */
export interface TextInsertionBackend {
  insert(text: string, method?: InsertMethod): Promise<void>;
  replaceSelection(text: string): Promise<void>;
  getSelectedText(): Promise<string | null>;
}

export type InsertMethod = "paste" | "type";

export interface Capabilities {
  insert: boolean;
  smartEditing: boolean;
  /** e.g. `linux-wayland-libei`, for display and bug reports. */
  backend: string;
  /** True for backends that have never been verified on real hardware. */
  experimental: boolean;
}

export function insertionCapabilities(): Promise<Capabilities> {
  return invoke<Capabilities>("insertion_capabilities");
}

export const textInsertion: TextInsertionBackend = {
  insert(text, method: InsertMethod = "paste") {
    return invoke<void>("insert_text", { text, method });
  },
  replaceSelection(text) {
    return invoke<void>("replace_selection", { text });
  },
  getSelectedText() {
    return invoke<string | null>("selected_text");
  },
};

// --- dictation session ------------------------------------------------------

export function dictationStart(model: string, language: string): Promise<void> {
  return invoke<void>("dictation_start", { modelId: model, language });
}

/** Feed a chunk of 16 kHz mono PCM; resolves with the transcript so far. */
export function dictationPush(chunk: Float32Array): Promise<string> {
  const bytes = new Uint8Array(
    chunk.buffer,
    chunk.byteOffset,
    chunk.byteLength,
  );
  return invoke<string>("dictation_push", bytes);
}

/** Finish the utterance. Returns the final text whether or not it was inserted. */
export function dictationStop(
  insert: boolean,
  method: InsertMethod,
): Promise<string> {
  return invoke<string>("dictation_stop", { insert, method });
}

export function dictationCancel(): Promise<void> {
  return invoke<void>("dictation_cancel");
}

// --- global hotkey ----------------------------------------------------------

/** The accelerator currently bound, or null when no shortcut is installed. */
export function globalShortcutStatus(): Promise<string | null> {
  return invoke<string | null>("global_shortcut_status");
}

export function installGlobalShortcut(accelerator: string): Promise<void> {
  return invoke<void>("install_global_shortcut", { accelerator });
}

export function removeGlobalShortcut(): Promise<void> {
  return invoke<void>("remove_global_shortcut");
}
