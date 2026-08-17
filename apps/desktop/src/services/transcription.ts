import { Channel, invoke } from "@tauri-apps/api/core";
import type { DownloadProgress, ModelInfo } from "../types";

/** Human-readable download size. Catalog entries are hundreds of MB to ~2.6 GB. */
export function formatBytes(bytes: number): string {
  return bytes >= 1e9
    ? `${(bytes / 1e9).toFixed(1)} GB`
    : `${Math.round(bytes / 1e6)} MB`;
}

export function listModels(): Promise<ModelInfo[]> {
  return invoke<ModelInfo[]>("list_models");
}

/** Locale tags the model accepts; empty for English-only models. */
export function modelLanguages(id: string): Promise<string[]> {
  return invoke<string[]>("model_languages", { id });
}

export function unloadModel(): Promise<void> {
  return invoke<void>("unload_model");
}

export function downloadModel(
  id: string,
  onProgress: (p: DownloadProgress) => void,
): Promise<void> {
  const channel = new Channel<DownloadProgress>();
  channel.onmessage = onProgress;
  return invoke<void>("download_model", { id, onProgress: channel });
}

export function deleteModel(id: string): Promise<void> {
  return invoke<void>("delete_model", { id });
}
