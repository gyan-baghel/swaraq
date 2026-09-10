export type SessionPhase =
  | "idle"
  | "starting"
  | "listening"
  | "transcribing"
  | "inserting"
  | "completed"
  | "cancelled"
  | "error";
export interface SessionError {
  code: string;
  message: string;
}
export type HistoryStatus = "not-requested" | "pending" | "saved" | "failed";
export interface SessionSnapshot {
  sessionId: string | null;
  revision: number;
  mode: "dictation" | "scratchpad";
  phase: SessionPhase;
  partialText: string;
  finalText: string | null;
  outcome:
    | "inserted"
    | "scratchpad-ready"
    | "no-speech"
    | "insertion-failed"
    | "cancelled"
    | null;
  error: SessionError | null;
  history: { status: HistoryStatus; error: SessionError | null };
}
export interface AudioLevel {
  sessionId: string;
  sequence: number;
  level: number;
}
export const IDLE_SESSION: SessionSnapshot = {
  sessionId: null,
  revision: 0,
  mode: "dictation",
  phase: "idle",
  partialText: "",
  finalText: null,
  outcome: null,
  error: null,
  history: { status: "not-requested", error: null },
};
export const isTerminal = (phase: SessionPhase) =>
  ["idle", "completed", "cancelled", "error"].includes(phase);

export function newerSnapshot(current: SessionSnapshot, next: SessionSnapshot) {
  return next.revision > current.revision ? next : current;
}
