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

/**
 * Send 16 kHz mono PCM for transcription.
 *
 * The samples go over as the raw request body rather than JSON — a 30 s clip
 * is ~1.9 MB of floats, which JSON would inflate roughly fivefold. Model and
 * language ride along as invoke headers.
 */
export function transcribe(
  samples: Float32Array,
  options: { model: string; language: string },
): Promise<string> {
  const bytes = new Uint8Array(
    samples.buffer,
    samples.byteOffset,
    samples.byteLength,
  );
  return invoke<string>("transcribe", bytes, {
    headers: { "x-model": options.model, "x-language": options.language },
  });
}
