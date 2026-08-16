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
  /** e.g. `linux-uinput`, for display and bug reports. */
  backend: string;
  /** True for backends that have never been verified on real hardware. */
  experimental: boolean;
  /** False where paste-vs-type is not a real choice (Linux types directly). */
  honoursInsertMethod: boolean;
  /** A one-time system grant is missing; offer to perform it. */
  setupRequired: boolean;
}

/** Why typing into other windows is or is not available (Linux). */
export interface InputAccessStatus {
  moduleLoaded: boolean;
  devicePresent: boolean;
  writable: boolean;
  layout: string | null;
  layoutSupported: boolean;
  ready: boolean;
  /** One sentence explaining the current state, written for the user. */
  detail: string;
}

export function inputAccessStatus(): Promise<InputAccessStatus | null> {
  return invoke<InputAccessStatus | null>("input_access_status");
}

/** Runs the one-time grant behind a single polkit prompt. */
export function grantInputAccess(): Promise<InputAccessStatus | null> {
  return invoke<InputAccessStatus | null>("grant_input_access");
}

/** The exact script the grant will run, so it can be shown before prompting. */
export function inputAccessScript(): Promise<string> {
  return invoke<string>("input_access_script");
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

export function dictationStart(
  model: string,
  language: string,
  device: string | null,
): Promise<void> {
  return invoke<void>("dictation_start", { modelId: model, language, device });
}

/** Microphone names reported by the native audio backend. */
export function audioDevices(): Promise<string[]> {
  return invoke<string[]>("audio_devices");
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
