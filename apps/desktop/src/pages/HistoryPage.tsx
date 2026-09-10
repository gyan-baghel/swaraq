import { useDiagnosticRender } from "../lib/diagnostics";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
  ArrowLeft,
  Check,
  Copy,
  History,
  Mic,
  Search,
  ShieldCheck,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import { useApp } from "../app/AppProvider";
import { SettingsButton } from "../components/SettingsControls";
import type { HistoryEntry } from "../types";

const dayKey = (date: Date) =>
  `${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`;

function dayLabel(date: Date, now: Date) {
  if (dayKey(date) === dayKey(now)) return "Today";
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (dayKey(date) === dayKey(yesterday)) return "Yesterday";
  return date.toLocaleDateString(undefined, {
    day: "numeric",
    month: "long",
    year: date.getFullYear() === now.getFullYear() ? undefined : "numeric",
  });
}

export interface HistoryGroup {
  key: string;
  label: string;
  entries: HistoryEntry[];
}

/**
 * Bucket transcripts by calendar day, preserving the newest-first order the
 * store already keeps them in. The day is carried by the group heading so each
 * row only has to show a clock time.
 */
export function groupByDay(
  entries: HistoryEntry[],
  now = Date.now(),
): HistoryGroup[] {
  const today = new Date(now);
  const groups: HistoryGroup[] = [];
  for (const entry of entries) {
    const parsed = Date.parse(entry.createdAt);
    const date = new Date(parsed);
    const key = Number.isNaN(parsed) ? "undated" : dayKey(date);
    const label = Number.isNaN(parsed) ? "Earlier" : dayLabel(date, today);
    const last = groups[groups.length - 1];
    if (last?.key === key) last.entries.push(entry);
    else groups.push({ key, label, entries: [entry] });
  }
  return groups;
}

function clockTime(iso: string) {
  const parsed = Date.parse(iso);
  if (Number.isNaN(parsed)) return "";
  return new Date(parsed).toLocaleTimeString(undefined, {
    hour: "2-digit",
    minute: "2-digit",
  });
}

export default function HistoryPage() {
  useDiagnosticRender("render.history");
  const { history, settings } = useApp();
  const navigate = useNavigate();
  const [query, setQuery] = useState("");
  const [copied, setCopied] = useState<string | null>(null);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(null), 1600);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const filtered = useMemo(() => {
    const needle = query.trim().toLocaleLowerCase();
    if (!needle) return history.entries;
    return history.entries.filter((entry) =>
      entry.text.toLocaleLowerCase().includes(needle),
    );
  }, [history.entries, query]);

  const groups = useMemo(() => groupByDay(filtered), [filtered]);

  const copy = async (id: string, text: string) => {
    await writeText(text).catch(() => undefined);
    setCopied(id);
  };

  const total = history.entries.length;
  const searching = query.trim().length > 0;

  return (
    <main className="flex h-full min-h-0 flex-col overflow-hidden">
      <div className="min-h-0 flex-1 overflow-y-auto px-5 py-5 md:px-8">
        <div className="mx-auto max-w-3xl">
          {/* No page header: the title bar already says which surface this is,
              and a second banded bar directly under it was pure chrome. What
              stays is navigation and the search control, on one bare row. */}
          <h1 className="sr-only">History</h1>
          <div className="mb-4 flex items-center gap-2">
            <button
              type="button"
              onClick={() => navigate("/")}
              className="grid size-8 shrink-0 place-items-center rounded-md text-subtle transition-colors hover:bg-raised hover:text-ink"
            >
              <ArrowLeft aria-hidden="true" className="size-4" />
              <span className="sr-only">Back</span>
            </button>

            {total > 0 && (
              <div className="relative min-w-0 flex-1">
                <Search
                  aria-hidden="true"
                  className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-subtle"
                />
                <input
                  type="text"
                  value={query}
                  onChange={(event) => setQuery(event.target.value)}
                  aria-label="Search transcripts"
                  placeholder="Search transcripts"
                  className="h-9 w-full rounded-lg border border-line-strong bg-surface pr-9 pl-9 text-sm text-ink placeholder:text-subtle"
                />
                {searching && (
                  <button
                    type="button"
                    aria-label="Clear search"
                    onClick={() => setQuery("")}
                    className="absolute top-1/2 right-1.5 grid size-6 -translate-y-1/2 place-items-center rounded-md text-subtle transition-colors hover:bg-raised hover:text-ink"
                  >
                    <X aria-hidden="true" className="size-3.5" />
                  </button>
                )}
              </div>
            )}

            {/* Only while filtering, when the number is actually news. */}
            {searching && (
              <p className="shrink-0 text-xs text-subtle tabular-nums">
                {filtered.length} of {total}
              </p>
            )}
          </div>

          {total === 0 ? (
            settings.historyEnabled ? (
              <EmptyState icon={Mic} title="No transcripts yet">
                Anything you dictate from now on will collect here, on this
                device only.
              </EmptyState>
            ) : (
              <EmptyState
                icon={History}
                title="History is turned off"
                action={
                  <SettingsButton
                    icon={ShieldCheck}
                    label="Open Privacy & data"
                    onClick={() => navigate("/settings/privacy")}
                  />
                }
              >
                Swaraq is not keeping a record of what you dictate. Turn on
                local history to store transcripts on this device.
              </EmptyState>
            )
          ) : filtered.length === 0 ? (
            <EmptyState
              icon={Search}
              title="No matches"
              action={
                <SettingsButton
                  icon={X}
                  label="Clear search"
                  tone="ghost"
                  onClick={() => setQuery("")}
                />
              }
            >
              Nothing in your history matches “{query.trim()}”.
            </EmptyState>
          ) : (
            <>
              {!settings.historyEnabled && (
                <p className="mb-4 rounded-[10px] border border-line bg-surface px-4 py-3 text-xs leading-5 text-muted">
                  History is turned off, so nothing new is being stored. These
                  transcripts were kept before it was switched off.
                </p>
              )}
              {groups.map((group) => (
                <section key={group.key} className="mb-5 last:mb-0">
                  <h2 className="sticky top-0 z-10 bg-canvas py-1.5 text-xs font-semibold tracking-wide text-subtle uppercase">
                    {group.label}
                  </h2>
                  <ul className="divide-y divide-line overflow-hidden rounded-[10px] border border-line bg-surface">
                    {group.entries.map((entry) => (
                      <li
                        key={entry.id}
                        className="flex items-start gap-3 px-4 py-3"
                      >
                        <div className="min-w-0 flex-1">
                          <p className="text-sm leading-6 whitespace-pre-wrap text-ink">
                            {entry.text}
                          </p>
                          <p className="mt-1.5 text-xs text-subtle tabular-nums">
                            {clockTime(entry.createdAt)}
                          </p>
                        </div>
                        <div className="flex shrink-0 items-center gap-0.5">
                          <button
                            type="button"
                            aria-label={
                              copied === entry.id
                                ? "Transcript copied"
                                : "Copy transcript"
                            }
                            onClick={() => void copy(entry.id, entry.text)}
                            className="grid size-7 place-items-center rounded-md text-subtle transition-colors hover:bg-raised hover:text-ink"
                          >
                            {copied === entry.id ? (
                              <Check
                                aria-hidden="true"
                                className="size-4 text-success"
                              />
                            ) : (
                              <Copy aria-hidden="true" className="size-4" />
                            )}
                          </button>
                          <button
                            type="button"
                            aria-label="Delete transcript"
                            onClick={() => history.remove(entry.id)}
                            className="grid size-7 place-items-center rounded-md text-subtle transition-colors hover:bg-danger-soft hover:text-danger"
                          >
                            <Trash2 aria-hidden="true" className="size-4" />
                          </button>
                        </div>
                      </li>
                    ))}
                  </ul>
                </section>
              ))}
            </>
          )}
        </div>
      </div>
    </main>
  );
}

function EmptyState({
  icon: Icon,
  title,
  action,
  children,
}: {
  icon: typeof Mic;
  title: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="rounded-[10px] border border-line bg-surface px-6 py-12 text-center">
      <Icon aria-hidden="true" className="mx-auto size-6 text-subtle" />
      <p className="mt-3 text-sm font-medium text-ink">{title}</p>
      <p className="mx-auto mt-1 max-w-sm text-sm leading-6 text-muted">
        {children}
      </p>
      {action && <div className="mt-4 flex justify-center">{action}</div>}
    </div>
  );
}
