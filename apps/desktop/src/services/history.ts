import { invoke } from "@tauri-apps/api/core";
import type { HistoryEntry } from "../types";
import { storageTransport, type StorageSnapshot } from "./storage";
export const historyTransport = storageTransport<HistoryEntry[]>("history");
export const historyUpsert = (entry: HistoryEntry) =>
  invoke<
    StorageSnapshot<HistoryEntry[]> & {
      status: "saved" | "not-requested" | "failed";
    }
  >("history_upsert", { entry });
export const historyDelete = (id: string | null) =>
  invoke<StorageSnapshot<HistoryEntry[]>>("history_delete", { id });
export const historyRetry = (operation: "load" | "save") =>
  invoke<StorageSnapshot<HistoryEntry[]>>("history_retry", { operation });
export const historyUpdateOutcome = (
  id: string,
  outcome: HistoryEntry["outcome"],
) =>
  invoke<StorageSnapshot<HistoryEntry[]>>("history_update_outcome", {
    id,
    outcome,
  });
