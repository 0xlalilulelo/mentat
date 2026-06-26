import { useState, type ReactNode } from "react";
import { Pill } from "./ui";

// A reusable, collapsible in-app help surface in the "Scholarly Instrument"
// look. Generic by design — it knows nothing of any subject or screen; callers
// pass plain steps describing an *engine* feature (PRD §11.1 stays satisfied).
// Consumed by Palaces and Train as a richer empty-state / how-to.

export interface GuideStep {
  title: string;
  body: ReactNode;
}

interface GuideProps {
  title: string;
  intro?: ReactNode;
  steps: GuideStep[];
  note?: ReactNode;
  // Open on first render. When a screen is empty this doubles as the empty-state.
  defaultOpen?: boolean;
  // When set, the collapsed/expanded choice is remembered across sessions
  // (localStorage — strictly on-device, no network).
  storageKey?: string;
}

function readStored(key: string | undefined, fallback: boolean): boolean {
  if (!key) return fallback;
  try {
    const v = window.localStorage.getItem(key);
    return v === null ? fallback : v === "1";
  } catch {
    return fallback;
  }
}

export function Guide({ title, intro, steps, note, defaultOpen = false, storageKey }: GuideProps) {
  const [open, setOpen] = useState(() => readStored(storageKey, defaultOpen));

  const toggle = () => {
    setOpen((prev) => {
      const next = !prev;
      if (storageKey) {
        try {
          window.localStorage.setItem(storageKey, next ? "1" : "0");
        } catch {
          /* private mode / quota — non-fatal, just don't persist */
        }
      }
      return next;
    });
  };

  return (
    <section className={`guide ${open ? "guide-open" : ""}`}>
      <button
        type="button"
        className="guide-head"
        aria-expanded={open}
        onClick={toggle}
      >
        <span className="guide-caret" aria-hidden="true">
          {open ? "▾" : "▸"}
        </span>
        <Pill tone="accent">Guide</Pill>
        <span className="guide-title">{title}</span>
        <span className="guide-hint">{open ? "Hide" : "How it works"}</span>
      </button>

      {open && (
        <div className="guide-body">
          {intro && <p className="guide-intro">{intro}</p>}
          <ol className="guide-steps">
            {steps.map((s, i) => (
              <li key={i} className="guide-step">
                <span className="guide-num">{i + 1}</span>
                <div className="guide-step-text">
                  <div className="guide-step-title">{s.title}</div>
                  <div className="guide-step-body">{s.body}</div>
                </div>
              </li>
            ))}
          </ol>
          {note && <p className="guide-note">{note}</p>}
        </div>
      )}
    </section>
  );
}
