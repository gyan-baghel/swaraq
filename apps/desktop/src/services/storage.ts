import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface StorageError {
  operation: string;
  code: string;
  message: string;
  retryable: boolean;
}
export interface StorageSnapshot<T> {
  value: T;
  revision: number;
  ready: boolean;
  persistence: "loading" | "saved" | "unsaved" | "error";
  error: StorageError | null;
  warnings: string[];
  appliedHoldKey: string | null;
  applicationError: StorageError | null;
}
export function storageTransport<T>(name: "settings" | "history") {
  return {
    snapshot: () => invoke<StorageSnapshot<T>>(`${name}_snapshot`),
    subscribe: (callback: (snapshot: StorageSnapshot<T>) => void) =>
      listen<StorageSnapshot<T>>(`${name}-changed`, (event) =>
        callback(event.payload),
      ),
  };
}
export function storageMessage(error: unknown): string {
  if (error && typeof error === "object" && "message" in error)
    return String(error.message);
  return String(error);
}
