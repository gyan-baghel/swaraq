import { Check, ChevronDown } from "lucide-react";
import {
  Children,
  isValidElement,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";

/**
 * A themed select, in place of the native control.
 *
 * A native `<select>` renders its option list through the OS, which ignores the
 * app's palette entirely — on Linux/WebKit the popup arrives in GTK colours and
 * stays light while the app is dark. This owns the list so it can be themed,
 * at the cost of having to implement the listbox keyboard contract by hand.
 *
 * The list is portalled to `document.body` because `SettingsGroup` clips its
 * children with `overflow-hidden`; an absolutely positioned menu inside a row
 * would be cut off at the group's edge. The `dark` class lives on the root
 * element as well as the shell, so palette tokens still resolve out there.
 */

/** Declares one option. Rendered by {@link Select}, never on its own. */
export function SelectItem(_props: {
  value: string;
  children: ReactNode;
  disabled?: boolean;
}): null {
  return null;
}

interface Option {
  value: string;
  label: ReactNode;
  disabled: boolean;
  text: string;
}

/** Flatten a node to plain text, for typeahead and the trigger's own label. */
function textOf(node: ReactNode): string {
  if (node === null || node === undefined || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(textOf).join("");
  if (isValidElement(node))
    return textOf((node.props as { children?: ReactNode }).children);
  return "";
}

const MENU_MAX_HEIGHT = 288;
const MENU_MARGIN = 8;

export function Select({
  label,
  value,
  onValueChange,
  children,
  disabled = false,
  placeholder = "Select…",
  className = "",
}: {
  label: string;
  value: string;
  onValueChange: (value: string) => void;
  children: ReactNode;
  disabled?: boolean;
  placeholder?: string;
  className?: string;
}) {
  const options = useMemo<Option[]>(
    () =>
      Children.toArray(children)
        .filter(
          (child): child is React.ReactElement<Parameters<typeof SelectItem>[0]> =>
            isValidElement(child) && child.type === SelectItem,
        )
        .map((child) => ({
          value: child.props.value,
          label: child.props.children,
          disabled: child.props.disabled ?? false,
          text: textOf(child.props.children),
        })),
    [children],
  );

  const id = useId();
  const triggerRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const typeahead = useRef({ query: "", at: 0 });
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const [rect, setRect] = useState<{
    left: number;
    top: number;
    width: number;
    flip: boolean;
  } | null>(null);

  const selected = options.findIndex((option) => option.value === value);
  const current = selected >= 0 ? options[selected] : undefined;

  const place = useCallback(() => {
    const trigger = triggerRef.current;
    if (!trigger) return;
    const box = trigger.getBoundingClientRect();
    const below = window.innerHeight - box.bottom - MENU_MARGIN;
    const above = box.top - MENU_MARGIN;
    // Open upward only when there is genuinely more room there.
    const flip = below < Math.min(MENU_MAX_HEIGHT, above) && above > below;
    setRect({
      left: box.left,
      top: flip ? box.top - MENU_MARGIN : box.bottom + 4,
      width: box.width,
      flip,
    });
  }, []);

  const openMenu = useCallback(() => {
    if (disabled || options.length === 0) return;
    place();
    setActive(selected >= 0 ? selected : 0);
    setOpen(true);
  }, [disabled, options.length, place, selected]);

  const close = useCallback((refocus = true) => {
    setOpen(false);
    if (refocus) triggerRef.current?.focus();
  }, []);

  const commit = useCallback(
    (index: number) => {
      const option = options[index];
      if (!option || option.disabled) return;
      onValueChange(option.value);
      close();
    },
    [close, onValueChange, options],
  );

  // Keep the menu glued to its trigger while the settings pane scrolls.
  useLayoutEffect(() => {
    if (!open) return;
    place();
    const onScroll = () => place();
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onScroll);
    return () => {
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onScroll);
    };
  }, [open, place]);

  useEffect(() => {
    if (!open) return;
    listRef.current
      ?.querySelector<HTMLElement>(`[data-index="${active}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [active, open]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (
        !listRef.current?.contains(target) &&
        !triggerRef.current?.contains(target)
      )
        close(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    return () => document.removeEventListener("pointerdown", onPointerDown);
  }, [close, open]);

  const step = (from: number, delta: number) => {
    for (let i = from + delta; i >= 0 && i < options.length; i += delta)
      if (!options[i].disabled) return i;
    return from;
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (!open) {
      if (["Enter", " ", "ArrowDown", "ArrowUp"].includes(event.key)) {
        event.preventDefault();
        openMenu();
      }
      return;
    }
    switch (event.key) {
      case "Escape":
        event.preventDefault();
        close();
        break;
      case "Tab":
        close(false);
        break;
      case "Enter":
      case " ":
        event.preventDefault();
        commit(active);
        break;
      case "ArrowDown":
        event.preventDefault();
        setActive((index) => step(index, 1));
        break;
      case "ArrowUp":
        event.preventDefault();
        setActive((index) => step(index, -1));
        break;
      case "Home":
        event.preventDefault();
        setActive(step(-1, 1));
        break;
      case "End":
        event.preventDefault();
        setActive(step(options.length, -1));
        break;
      default: {
        // Typeahead: a 40-locale language list is unusable without it.
        if (event.key.length !== 1 || event.metaKey || event.ctrlKey) return;
        const now = Date.now();
        const state = typeahead.current;
        state.query = now - state.at > 500 ? event.key : state.query + event.key;
        state.at = now;
        const needle = state.query.toLocaleLowerCase();
        const hit = options.findIndex(
          (option) =>
            !option.disabled &&
            option.text.toLocaleLowerCase().startsWith(needle),
        );
        if (hit >= 0) setActive(hit);
      }
    }
  };

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        role="combobox"
        aria-label={label}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? `${id}-list` : undefined}
        aria-activedescendant={open ? `${id}-option-${active}` : undefined}
        disabled={disabled}
        onClick={() => (open ? close() : openMenu())}
        onKeyDown={onKeyDown}
        className={`flex h-9 w-full items-center justify-between gap-2 rounded-lg border border-line-strong bg-surface px-3 text-sm text-ink transition-colors hover:bg-raised disabled:pointer-events-none disabled:opacity-45 ${className}`}
      >
        <span className={`truncate ${current ? "" : "text-subtle"}`}>
          {current ? current.label : placeholder}
        </span>
        <ChevronDown
          aria-hidden="true"
          className="size-4 shrink-0 text-subtle"
        />
      </button>

      {open &&
        rect &&
        createPortal(
          <div
            ref={listRef}
            id={`${id}-list`}
            role="listbox"
            aria-label={label}
            style={{
              position: "fixed",
              left: rect.left,
              width: Math.max(rect.width, 128),
              maxHeight: MENU_MAX_HEIGHT,
              ...(rect.flip
                ? { bottom: window.innerHeight - rect.top }
                : { top: rect.top }),
            }}
            className="z-50 overflow-y-auto rounded-lg border border-line bg-surface p-1 shadow-[0_12px_32px_-8px_rgb(0_0_0_/_0.35)]"
          >
            {options.map((option, index) => (
              <div
                key={option.value}
                id={`${id}-option-${index}`}
                data-index={index}
                role="option"
                aria-selected={option.value === value}
                aria-disabled={option.disabled || undefined}
                onPointerEnter={() => !option.disabled && setActive(index)}
                onClick={() => commit(index)}
                className={[
                  "relative flex cursor-pointer items-center rounded-md py-1.5 pr-2 pl-8 text-sm select-none",
                  option.disabled
                    ? "pointer-events-none opacity-45"
                    : index === active
                      ? "bg-raised text-ink"
                      : "text-ink",
                ].join(" ")}
              >
                {option.value === value && (
                  <Check
                    aria-hidden="true"
                    className="absolute left-2 size-4 text-ink"
                  />
                )}
                <span className="truncate">{option.label}</span>
              </div>
            ))}
          </div>,
          document.body,
        )}
    </>
  );
}
