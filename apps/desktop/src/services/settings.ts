import { invoke } from "@tauri-apps/api/core";
import type { AppSettings } from "../types";
import { storageTransport, type StorageSnapshot } from "./storage";
export type Appearance = "system" | "light" | "dark";
export type Settings = AppSettings & { appearance: Appearance };
export const settingsTransport = storageTransport<Settings>("settings");
export const settingsUpdate = (patch: Partial<Settings>) =>
  invoke<StorageSnapshot<Settings>>("settings_update", { patch });
export const settingsReset = () =>
  invoke<StorageSnapshot<Settings>>("settings_reset");
export const settingsRetry = (operation: "load" | "save" | "apply") =>
  invoke<StorageSnapshot<Settings>>("settings_retry", { operation });
export const importAppearance = (appearance: Appearance) =>
  invoke<StorageSnapshot<Settings>>("settings_import_appearance", {
    appearance,
  });
