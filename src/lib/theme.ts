// Theme selection per the Brand Language (docs/brand.md rev 1.0, §03/§08):
// two themes, one token set — dark obsidian is the product default. An explicit
// choice persists in localStorage; "system" follows the OS preference live.
export type ThemeChoice = "light" | "dark" | "system";
export type ResolvedTheme = "light" | "dark";

export const THEME_KEY = "mentat.theme";

// Fired on window whenever the applied theme (or stored choice) changes, so
// every control that shows theme state — the title-bar toggle, the Settings
// panel — stays in sync regardless of which one made the change.
const THEME_EVENT = "mentat:theme";

export function storedChoice(): ThemeChoice {
  const v = localStorage.getItem(THEME_KEY);
  return v === "light" || v === "dark" || v === "system" ? v : "dark";
}

function resolve(choice: ThemeChoice): ResolvedTheme {
  if (choice === "system") {
    return window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
  }
  return choice;
}

export function resolvedTheme(): ResolvedTheme {
  return document.documentElement.dataset.theme === "light" ? "light" : "dark";
}

function setResolved(theme: ResolvedTheme): void {
  document.documentElement.dataset.theme = theme;
  window.dispatchEvent(new CustomEvent(THEME_EVENT));
}

export function applyChoice(choice: ThemeChoice): void {
  localStorage.setItem(THEME_KEY, choice);
  setResolved(resolve(choice));
}

/** Flip between light and dark as an explicit choice (leaves "system" mode). */
export function toggleTheme(): void {
  applyChoice(resolvedTheme() === "dark" ? "light" : "dark");
}

/** Subscribe to theme changes; returns the unsubscribe function. */
export function onThemeChange(cb: () => void): () => void {
  window.addEventListener(THEME_EVENT, cb);
  return () => window.removeEventListener(THEME_EVENT, cb);
}

/** Apply the stored choice now, and track OS changes while it is "system". */
export function initTheme(): void {
  setResolved(resolve(storedChoice()));
  window
    .matchMedia("(prefers-color-scheme: light)")
    .addEventListener("change", () => {
      if (storedChoice() === "system") {
        setResolved(resolve("system"));
      }
    });
}
