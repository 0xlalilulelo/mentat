import { describe, expect, it } from "vitest";
import { canSaveDraft, isDraftDirty, type LoadedNote } from "./noteDraft";

const loaded: LoadedNote = { id: 7, title: "Hobbes", body: "Leviathan" };

describe("isDraftDirty", () => {
  it("is clean when nothing is loaded", () => {
    expect(isDraftDirty(null, { title: "x", body: "y" })).toBe(false);
  });
  it("is clean when the draft matches what was loaded", () => {
    expect(isDraftDirty(loaded, { title: "Hobbes", body: "Leviathan" })).toBe(false);
  });
  it("is dirty when the title or the body differs", () => {
    expect(isDraftDirty(loaded, { title: "Hobbes!", body: "Leviathan" })).toBe(true);
    expect(isDraftDirty(loaded, { title: "Hobbes", body: "" })).toBe(true);
  });
});

// The editor's text must only ever be saved into the note it was loaded from.
describe("canSaveDraft", () => {
  it("allows saving the note that is both selected and loaded", () => {
    expect(canSaveDraft({ selectedId: 7, loaded, busy: false })).toBe(true);
  });
  it("refuses while another note is selected but not yet loaded", () => {
    // Selected moved to 8; the editor still holds note 7's text.
    expect(canSaveDraft({ selectedId: 8, loaded, busy: false })).toBe(false);
  });
  it("refuses when nothing is loaded or selected", () => {
    expect(canSaveDraft({ selectedId: 7, loaded: null, busy: false })).toBe(false);
    expect(canSaveDraft({ selectedId: null, loaded, busy: false })).toBe(false);
  });
  it("refuses while a save is already running", () => {
    expect(canSaveDraft({ selectedId: 7, loaded, busy: true })).toBe(false);
  });
});
