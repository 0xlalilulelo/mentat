/** The note whose text the editor currently holds, as it was loaded. */
export interface LoadedNote {
  id: number;
  title: string;
  body: string;
}

export interface Draft {
  title: string;
  body: string;
}

/** True when the editor differs from what was loaded (unsaved edits exist). */
export function isDraftDirty(loaded: LoadedNote | null, draft: Draft): boolean {
  if (!loaded) return false;
  return loaded.title !== draft.title || loaded.body !== draft.body;
}

/**
 * The editor's text may only be saved into the note it was loaded from. While
 * a newly selected note is still loading, the editor does not belong to it, so
 * saving is refused rather than writing one note's text into another.
 */
export function canSaveDraft(state: {
  selectedId: number | null;
  loaded: LoadedNote | null;
  busy: boolean;
}): boolean {
  const { selectedId, loaded, busy } = state;
  return !busy && loaded !== null && selectedId !== null && loaded.id === selectedId;
}
