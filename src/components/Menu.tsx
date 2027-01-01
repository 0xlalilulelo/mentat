import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";

export interface MenuItem {
  label: string;
  onSelect: () => void;
  /** Marks the option that is already in effect. */
  current?: boolean;
}

interface MenuProps {
  /** Accessible name for the trigger, e.g. "More actions for Republic". */
  label: string;
  items: MenuItem[];
}

/** Where focus goes for a key pressed inside an open menu of `count` items. */
function nextIndex(key: string, at: number, count: number): number | null {
  if (key === "ArrowDown") return (at + 1) % count;
  if (key === "ArrowUp") return (at - 1 + count) % count;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  return null;
}

/** A small "more actions" menu behind a ⋯ button. Arrow keys move through it;
 *  it closes on Escape, on a click or focus elsewhere, and after a choice. */
export function Menu({ label, items }: MenuProps) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLSpanElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLSpanElement>(null);

  const options = () => Array.from(list.current?.querySelectorAll<HTMLButtonElement>("button") ?? []);

  /** Close and hand focus back to the ⋯ button so it is not lost. */
  const dismiss = () => {
    setOpen(false);
    trigger.current?.focus();
  };

  useEffect(() => {
    if (!open) return;
    const all = options();
    (all.find((b) => b.classList.contains("current")) ?? all[0])?.focus();
    const onDown = (e: MouseEvent) => {
      if (root.current && !root.current.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [open]);

  if (items.length === 0) return null;

  const onKeyDown = (e: ReactKeyboardEvent) => {
    if (!open) return;
    if (e.key === "Escape") {
      e.preventDefault();
      dismiss();
      return;
    }
    const all = options();
    const to = nextIndex(e.key, all.indexOf(document.activeElement as HTMLButtonElement), all.length);
    if (to === null) return;
    e.preventDefault();
    all[to]?.focus();
  };

  return (
    <span
      className="menu"
      ref={root}
      onClick={(e) => e.stopPropagation()}
      // Keep focus where it is on a mouse press: WebKit would otherwise blur the
      // menu, closing it before the click on an item lands.
      onMouseDown={(e) => e.preventDefault()}
      onKeyDown={onKeyDown}
      onBlur={(e) => {
        if (!root.current?.contains(e.relatedTarget as Node | null)) setOpen(false);
      }}
    >
      <button
        type="button"
        ref={trigger}
        className="menu-trigger"
        aria-label={label}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        ⋯
      </button>
      {open && (
        <span className="menu-list" role="menu" ref={list}>
          {items.map((item) => (
            <button
              type="button"
              key={item.label}
              role="menuitem"
              className={`menu-item ${item.current ? "current" : ""}`}
              onClick={() => {
                dismiss();
                item.onSelect();
              }}
            >
              {item.label}
            </button>
          ))}
        </span>
      )}
    </span>
  );
}
