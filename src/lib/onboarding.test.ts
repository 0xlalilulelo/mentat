import { describe, expect, it } from "vitest";
import { NAV } from "./nav";
import {
  WELCOME_STEPS,
  dismissWelcome,
  isWelcomeDismissed,
  resetWelcome,
  shouldShowWelcome,
  type KeyValueStore,
} from "./onboarding";

function memoryStore(): KeyValueStore {
  const data = new Map<string, string>();
  return {
    getItem: (k) => data.get(k) ?? null,
    setItem: (k, v) => void data.set(k, v),
    removeItem: (k) => void data.delete(k),
  };
}

const brokenStore: KeyValueStore = {
  getItem: () => {
    throw new Error("storage unavailable");
  },
  setItem: () => {
    throw new Error("storage unavailable");
  },
  removeItem: () => {
    throw new Error("storage unavailable");
  },
};

describe("when the welcome page shows", () => {
  it("shows on a new vault that has not dismissed it", () => {
    expect(shouldShowWelcome({ dismissed: false, cards: 0 })).toBe(true);
  });

  it("stays away once dismissed", () => {
    expect(shouldShowWelcome({ dismissed: true, cards: 0 })).toBe(false);
  });

  it("stays away from a vault already in use", () => {
    expect(shouldShowWelcome({ dismissed: false, cards: 1136 })).toBe(false);
  });

  it("stays away until the vault's state is known", () => {
    expect(shouldShowWelcome({ dismissed: false, cards: null })).toBe(false);
  });
});

describe("remembering the dismissal", () => {
  it("is not dismissed at first, then is, then can be reset", () => {
    const store = memoryStore();
    expect(isWelcomeDismissed(store)).toBe(false);
    dismissWelcome(store);
    expect(isWelcomeDismissed(store)).toBe(true);
    resetWelcome(store);
    expect(isWelcomeDismissed(store)).toBe(false);
  });

  it("never throws when storage is unavailable, and does not nag", () => {
    expect(isWelcomeDismissed(brokenStore)).toBe(true);
    expect(() => dismissWelcome(brokenStore)).not.toThrow();
    expect(() => resetWelcome(brokenStore)).not.toThrow();
  });
});

describe("the welcome steps", () => {
  it("fits on one page", () => {
    expect(WELCOME_STEPS.length).toBeGreaterThanOrEqual(3);
    expect(WELCOME_STEPS.length).toBeLessThanOrEqual(5);
    for (const step of WELCOME_STEPS) {
      expect(step.title.trim()).not.toBe("");
      expect(step.body.length).toBeGreaterThan(20);
      expect(step.body.length, step.title).toBeLessThan(320);
    }
  });

  it("only sends people to screens that are in the sidebar", () => {
    const offered = new Set(NAV.map((n) => n.id));
    for (const step of WELCOME_STEPS) {
      if (step.goTo) expect(offered.has(step.goTo), step.title).toBe(true);
    }
  });

  it("starts with linking books, the one thing a new user must do", () => {
    expect(WELCOME_STEPS[0].goTo).toBe("settings");
    expect(WELCOME_STEPS[0].body).toMatch(/books?/i);
  });
});
