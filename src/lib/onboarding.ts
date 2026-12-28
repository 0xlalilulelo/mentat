// First-run welcome: one page that tells a new user what to do first. Shown
// once on a vault that has not been used yet; reopenable from Settings → About.
import type { View } from "./nav";

export interface WelcomeStep {
  title: string;
  body: string;
  /** Screen this step's button opens, if it has one. */
  goTo?: View;
  action?: string;
}

export const WELCOME_STEPS: readonly WelcomeStep[] = [
  {
    title: "Link your books",
    body:
      "Mentat comes with the reading plan, not the books. Point it at the folder where you keep " +
      "your EPUBs and PDFs and it matches them to the plan; you confirm the matches before " +
      "anything is linked. Files stay where they are.",
    goTo: "settings",
    action: "Link my books",
  },
  {
    title: "Follow Today",
    body:
      "Today shows your next step on each active track. Read opens the book where you left " +
      "off; Done ticks the chapter and brings up the next one. There is nothing to schedule.",
    goTo: "today",
    action: "Go to Today",
  },
  {
    title: "Review a little each day",
    body:
      "Review brings cards back just before you would forget them. To start on New Testament " +
      "Greek, import the bundled card packs from Settings. Highlights you make while reading " +
      "resurface on Today.",
  },
  {
    title: "Make the curriculum yours",
    body:
      "Curriculum lists every track. Archive the ones you do not want and they disappear from " +
      "Today; you can bring them back at any time.",
    goTo: "curriculum",
    action: "See the curriculum",
  },
];

/** The slice of `localStorage` this module needs (injectable for tests). */
export interface KeyValueStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

const DISMISSED_KEY = "mentat.welcomeDismissed";

/** Storage that cannot be read counts as dismissed: better silent than nagging. */
export function isWelcomeDismissed(store: KeyValueStore): boolean {
  try {
    return store.getItem(DISMISSED_KEY) === "1";
  } catch {
    return true;
  }
}

export function dismissWelcome(store: KeyValueStore): void {
  try {
    store.setItem(DISMISSED_KEY, "1");
  } catch {
    // Nothing to do: the page simply shows again next launch.
  }
}

export function resetWelcome(store: KeyValueStore): void {
  try {
    store.removeItem(DISMISSED_KEY);
  } catch {
    // Nothing to do: the caller shows the page directly anyway.
  }
}

interface WelcomeSignals {
  dismissed: boolean;
  /** Cards in the vault, or null while that is still unknown. */
  cards: number | null;
}

/** A vault with cards is already in use; its owner does not need the tour. */
export function shouldShowWelcome({ dismissed, cards }: WelcomeSignals): boolean {
  return !dismissed && cards === 0;
}
