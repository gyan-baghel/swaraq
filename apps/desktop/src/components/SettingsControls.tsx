import { Check } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { useEffect, useState } from "react";
import type { MouseEventHandler, ReactNode } from "react";

export function SettingsSection({
  title,
  description,
  children,
}: {
  title: string;
  description: string;
  children: ReactNode;
}) {
  const headingId = `settings-${title.toLowerCase().replace(/\s+/g, "-")}`;
  return (
    <section aria-labelledby={headingId} className="mx-auto max-w-2xl pb-10">
      <header className="mb-6">
        <h2
          id={headingId}
          className="text-lg font-semibold tracking-[-0.015em] text-ink"
        >
          {title}
        </h2>
        <p className="mt-1 max-w-prose text-sm leading-6 text-muted">
          {description}
        </p>
      </header>
      <div className="space-y-6">{children}</div>
    </section>
  );
}

/**
 * A set of related settings.
 *
 * Rows share one outline and are separated by hairlines rather than each
 * floating in its own card — the grouping is what tells the user these
 * settings belong together.
 */
export function SettingsGroup({
  label,
  children,
}: {
  label?: string;
  children: ReactNode;
}) {
  return (
    <div>
      {label && (
        <h3 className="mb-2 px-1 text-xs font-semibold tracking-wide text-subtle uppercase">
          {label}
        </h3>
      )}
      <div className="divide-y divide-line overflow-hidden rounded-[10px] border border-line bg-surface">
        {children}
      </div>
    </div>
  );
}

export function Control({
  icon: Icon,
  label,
  description,
  children,
}: {
  icon: LucideIcon;
  label: string;
  description?: string;
  children: ReactNode;
}) {
  // The icon, label, description and control are siblings of one grid so the
  // control can sit beside the label on wide rows and drop below it on narrow
  // ones without duplicating markup.
  return (
    <div className="grid grid-cols-[auto_1fr] items-center gap-x-3 gap-y-1 px-4 py-3 sm:grid-cols-[auto_1fr_auto]">
      <Icon
        aria-hidden="true"
        className="col-start-1 row-start-1 size-4 shrink-0 text-subtle"
      />
      <span className="col-start-2 row-start-1 min-w-0 text-sm font-medium text-ink">
        {label}
      </span>
      {description && (
        <p className="col-start-2 row-start-2 max-w-prose text-xs leading-5 text-muted">
          {description}
        </p>
      )}
      <div
        className={[
          "col-span-2 col-start-1 min-w-0 pt-1 pl-7",
          description ? "row-start-3" : "row-start-2",
          "sm:col-span-1 sm:col-start-3 sm:row-span-2 sm:row-start-1 sm:self-center sm:justify-self-end sm:pt-0 sm:pl-0",
        ].join(" ")}
      >
        {children}
      </div>
    </div>
  );
}

/** A plain row for content that is not a labelled control. */
export function SettingsRow({ children }: { children: ReactNode }) {
  return <div className="px-4 py-3">{children}</div>;
}

/** Explanatory text that sits outside a group, under it. */
export function SettingsNote({ children }: { children: ReactNode }) {
  return (
    <p className="px-1 text-xs leading-5 text-subtle">{children}</p>
  );
}

/** A physical key, as the user sees it on their keyboard. */
export function Kbd({
  children,
  size = "sm",
}: {
  children: ReactNode;
  size?: "sm" | "lg";
}) {
  return (
    <kbd
      className={[
        "inline-flex items-center rounded-md border border-line-strong bg-surface align-middle font-sans font-semibold text-ink",
        size === "lg" ? "h-8 px-2 text-xl" : "h-6 px-1.5 text-xs",
      ].join(" ")}
    >
      {children}
    </kbd>
  );
}

/**
 * A short-lived "that worked" flag for actions whose result is invisible.
 *
 * Writing to the clipboard changes nothing on screen, so the button itself has
 * to report back. Confirmation belongs on the control that was pressed rather
 * than in a toast: it cannot be missed, and it cannot pile up when several
 * actions are used in a row.
 */
export function useConfirmed(duration = 1600) {
  const [confirmed, setConfirmed] = useState(false);
  useEffect(() => {
    if (!confirmed) return;
    const timer = window.setTimeout(() => setConfirmed(false), duration);
    return () => window.clearTimeout(timer);
  }, [confirmed, duration]);
  return [confirmed, () => setConfirmed(true)] as const;
}

type SettingsButtonTone = "default" | "primary" | "danger" | "ghost";

export function SettingsButton({
  icon: Icon,
  label,
  onClick,
  disabled = false,
  tone = "default",
  className = "",
}: {
  icon: LucideIcon;
  label: ReactNode;
  onClick: MouseEventHandler<HTMLButtonElement>;
  disabled?: boolean;
  tone?: SettingsButtonTone;
  className?: string;
}) {
  const toneClass = {
    default:
      "border border-line-strong bg-surface text-ink hover:bg-raised active:bg-raised",
    primary:
      "border border-transparent bg-primary text-on-primary hover:bg-primary-hover",
    danger:
      "border border-transparent text-danger hover:bg-danger-soft active:bg-danger-soft",
    ghost: "border border-transparent text-muted hover:bg-raised hover:text-ink",
  }[tone];

  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onClick}
      className={`inline-flex h-9 shrink-0 items-center justify-center gap-2 rounded-lg px-3 text-sm font-medium transition-colors disabled:pointer-events-none disabled:opacity-45 ${toneClass} ${className}`}
    >
      <Icon aria-hidden="true" className="size-4 shrink-0 stroke-[1.75]" />
      <span className="truncate">{label}</span>
    </button>
  );
}


export function Toggle({
  checked,
  onChange,
  label,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-label={label}
      aria-checked={checked}
      onClick={() => onChange(!checked)}
      className={[
        "relative h-6 w-11 shrink-0 rounded-full transition-colors",
        checked ? "bg-primary" : "bg-line-strong",
      ].join(" ")}
    >
      <span
        aria-hidden="true"
        className={[
          "absolute top-0.5 left-0.5 size-5 rounded-full shadow-sm transition-transform duration-150",
          checked ? "translate-x-5 bg-on-primary" : "translate-x-0 bg-white",
        ].join(" ")}
      />
    </button>
  );
}

/**
 * A miniature of the app in one theme: title bar, then two lines of content.
 *
 * These are literals rather than palette tokens on purpose — tokens flip with
 * `.dark`, and a "Light" preview has to keep looking light while the app is in
 * dark mode. They mirror each mode's canvas, surface and line-strong.
 */
const PREVIEW = {
  light: { bar: "#f7f7f7", bg: "#ffffff", fg: "#cdcdcd" },
  dark: { bar: "#181818", bg: "#212121", fg: "#4d4d4d" },
} as const;

function ThemePreview({ tone }: { tone: "light" | "dark" }) {
  const theme = PREVIEW[tone];
  return (
    <span
      className="absolute inset-0 flex flex-col"
      style={{ backgroundColor: theme.bg }}
    >
      <span
        className="h-2.5 w-full shrink-0"
        style={{ backgroundColor: theme.bar }}
      />
      <span className="flex flex-1 flex-col justify-center gap-1 px-2">
        <span
          className="block h-1 w-3/5 rounded-full"
          style={{ backgroundColor: theme.fg }}
        />
        <span
          className="block h-1 w-2/5 rounded-full"
          style={{ backgroundColor: theme.fg }}
        />
      </span>
    </span>
  );
}

export function AppearanceCard({
  label,
  mode,
  selected,
  onSelect,
}: {
  label: string;
  mode: "light" | "dark" | "system";
  selected: boolean;
  onSelect: () => void;
}) {
  return (
    <button
      type="button"
      role="radio"
      aria-checked={selected}
      onClick={onSelect}
      className={[
        "flex flex-col gap-2 rounded-[10px] border p-2 text-left transition-colors",
        selected
          ? "border-primary bg-surface"
          : "border-line bg-surface hover:border-line-strong",
      ].join(" ")}
    >
      <span
        aria-hidden="true"
        className="relative block h-14 w-full overflow-hidden rounded-md border border-line"
      >
        {mode !== "dark" && <ThemePreview tone="light" />}
        {mode !== "light" && (
          // For "system" the dark half is clipped to the lower-right triangle,
          // so the two themes read as one switching surface rather than two
          // separate swatches sitting side by side.
          <span
            className="absolute inset-0"
            style={
              mode === "system"
                ? { clipPath: "polygon(100% 0, 100% 100%, 0 100%)" }
                : undefined
            }
          >
            <ThemePreview tone="dark" />
          </span>
        )}
      </span>
      <span className="flex items-center gap-1.5 px-0.5">
        <span
          className={[
            "flex-1 truncate text-sm",
            selected ? "font-semibold text-ink" : "font-medium text-muted",
          ].join(" ")}
        >
          {label}
        </span>
        {/* Selection is not signalled by the border colour alone. */}
        {selected && (
          <Check aria-hidden="true" className="size-4 shrink-0 text-ink" />
        )}
      </span>
    </button>
  );
}
