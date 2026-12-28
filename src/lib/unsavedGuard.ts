import { confirmAction } from "./confirm";

/**
 * A single app-wide "there are unsaved edits" flag. An editor sets it while its
 * draft is dirty; anything that would navigate away (sidebar, tabs, search
 * deep-links, selecting another item) awaits `confirmLeave()` first, so edits
 * are never dropped without the user saying so.
 */
let unsavedLabel: string | null = null;

/** Declare (or clear, with null) the thing that currently has unsaved edits. */
export function setUnsaved(label: string | null): void {
  unsavedLabel = label;
}

/** Resolve true if it is safe to navigate away (nothing unsaved, or the user agreed to discard). */
export async function confirmLeave(): Promise<boolean> {
  if (unsavedLabel === null) return true;
  const discard = await confirmAction(`Discard your unsaved changes to ${unsavedLabel}?`);
  if (discard) unsavedLabel = null;
  return discard;
}
