import { Check, Trash2, X, type LucideIcon } from "lucide-react";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";

type DialogTone = "default" | "danger";

interface MessageOptions {
  title: string;
  message?: string;
  confirmLabel?: string;
  confirmIcon?: LucideIcon;
}

interface ConfirmOptions extends MessageOptions {
  cancelLabel?: string;
  cancelIcon?: LucideIcon;
  tone?: DialogTone;
}

interface PromptOptions extends ConfirmOptions {
  initialValue?: string;
  inputLabel: string;
  placeholder?: string;
}

type DialogRequest =
  | { kind: "message"; options: MessageOptions; resolve: () => void }
  | {
      kind: "confirm";
      options: ConfirmOptions;
      resolve: (value: boolean) => void;
    }
  | {
      kind: "prompt";
      options: PromptOptions;
      resolve: (value: string | null) => void;
    };

interface AppDialogContextValue {
  alert: (options: MessageOptions) => Promise<void>;
  confirm: (options: ConfirmOptions) => Promise<boolean>;
  prompt: (options: PromptOptions) => Promise<string | null>;
}

const AppDialogContext = createContext<AppDialogContextValue | null>(null);

export function AppDialogProvider({ children }: { children: ReactNode }) {
  const [request, setRequest] = useState<DialogRequest | null>(null);
  const [input, setInput] = useState("");
  const queue = useRef<DialogRequest[]>([]);
  const current = useRef<DialogRequest | null>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const previousFocus = useRef<HTMLElement | null>(null);
  const ConfirmIcon =
    request?.options.confirmIcon ??
    (request?.kind !== "message" && request?.options.tone === "danger"
      ? Trash2
      : Check);
  const CancelIcon =
    request?.kind !== "message" ? (request?.options.cancelIcon ?? X) : X;

  const show = useCallback((next: DialogRequest) => {
    if (current.current) {
      queue.current.push(next);
      return;
    }
    previousFocus.current = document.activeElement as HTMLElement | null;
    current.current = next;
    setRequest(next);
  }, []);

  const alert = useCallback(
    (options: MessageOptions) =>
      new Promise<void>((resolve) =>
        show({ kind: "message", options, resolve }),
      ),
    [show],
  );
  const confirm = useCallback(
    (options: ConfirmOptions) =>
      new Promise<boolean>((resolve) =>
        show({ kind: "confirm", options, resolve }),
      ),
    [show],
  );
  const prompt = useCallback(
    (options: PromptOptions) =>
      new Promise<string | null>((resolve) =>
        show({ kind: "prompt", options, resolve }),
      ),
    [show],
  );

  const close = useCallback((value?: boolean | string | null) => {
    const active = current.current;
    if (!active) return;
    if (active.kind === "message") active.resolve();
    else if (active.kind === "confirm") active.resolve(value === true);
    else active.resolve(typeof value === "string" ? value : null);

    const next = queue.current.shift() ?? null;
    current.current = next;
    setRequest(next);
    if (!next) {
      window.setTimeout(() => {
        previousFocus.current?.focus();
        previousFocus.current = null;
      });
    }
  }, []);

  useEffect(() => {
    if (!request) return;
    setInput(
      request.kind === "prompt" ? (request.options.initialValue ?? "") : "",
    );
    window.setTimeout(() => {
      const preferred = dialogRef.current?.querySelector<HTMLElement>(
        "input, [data-primary]",
      );
      preferred?.focus();
    });
  }, [request]);

  useEffect(() => {
    if (!request) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        close();
      }
      if (event.key === "Tab" && dialogRef.current) {
        const focusable = Array.from(
          dialogRef.current.querySelectorAll<HTMLElement>(
            "input, button:not([disabled]), [tabindex]:not([tabindex='-1'])",
          ),
        );
        if (focusable.length === 0) return;
        const first = focusable[0];
        const last = focusable[focusable.length - 1];
        if (event.shiftKey && document.activeElement === first) {
          event.preventDefault();
          last.focus();
        } else if (!event.shiftKey && document.activeElement === last) {
          event.preventDefault();
          first.focus();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [close, request]);

  return (
    <AppDialogContext.Provider value={{ alert, confirm, prompt }}>
      {children}
      {request && (
        <div
          className="fixed inset-0 z-50 grid place-items-center bg-scrim p-5"
          onMouseDown={() => close()}
        >
          <div
            ref={dialogRef}
            role="dialog"
            aria-modal="true"
            aria-labelledby="app-dialog-title"
            aria-describedby={
              request.options.message ? "app-dialog-message" : undefined
            }
            className="w-full max-w-md rounded-xl border border-line bg-surface p-6 text-ink shadow-[0_24px_60px_-15px_rgba(10,12,28,0.45)]"
            onMouseDown={(event) => event.stopPropagation()}
          >
            <h2
              id="app-dialog-title"
              className="text-lg font-semibold tracking-[-0.015em]"
            >
              {request.options.title}
            </h2>
            {request.options.message && (
              <p
                id="app-dialog-message"
                className="mt-2 text-sm leading-6 text-muted"
              >
                {request.options.message}
              </p>
            )}

            {request.kind === "prompt" && (
              <label className="mt-5 block text-sm font-medium text-ink">
                {request.options.inputLabel}
                <input
                  value={input}
                  placeholder={request.options.placeholder}
                  onChange={(event) => setInput(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") {
                      event.preventDefault();
                      close(input);
                    }
                  }}
                  className="mt-2 h-10 w-full rounded-lg border border-line-strong bg-canvas px-3 text-sm text-ink placeholder:text-subtle"
                />
              </label>
            )}

            <div className="mt-6 flex justify-end gap-2">
              {request.kind !== "message" && (
                <button
                  type="button"
                  onClick={() => close()}
                  className="inline-flex h-9 items-center gap-2 rounded-lg border border-line-strong px-3.5 text-sm font-medium text-ink transition-colors hover:bg-raised"
                >
                  <CancelIcon aria-hidden="true" className="size-4" />
                  {request.options.cancelLabel ?? "Cancel"}
                </button>
              )}
              <button
                data-primary
                type="button"
                onClick={() => close(request.kind === "prompt" ? input : true)}
                className={[
                  "inline-flex h-9 items-center gap-2 rounded-lg px-3.5 text-sm font-medium transition-colors",
                  request.kind !== "message" &&
                  request.options.tone === "danger"
                    ? "bg-danger-solid text-white hover:brightness-110"
                    : "bg-primary text-on-primary hover:bg-primary-hover",
                ].join(" ")}
              >
                <ConfirmIcon aria-hidden="true" className="size-4" />
                {request.options.confirmLabel ??
                  (request.kind === "message" ? "OK" : "Confirm")}
              </button>
            </div>
          </div>
        </div>
      )}
    </AppDialogContext.Provider>
  );
}

export function useAppDialog() {
  const context = useContext(AppDialogContext);
  if (!context)
    throw new Error("useAppDialog must be used inside AppDialogProvider");
  return context;
}
