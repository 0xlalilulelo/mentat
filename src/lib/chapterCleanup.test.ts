import { describe, expect, it } from "vitest";
import { cleanupPrompt, cleanupResult, hasCleanup } from "./chapterCleanup";
import type { SubunitPruneReport } from "../api/types";

const none: SubunitPruneReport = {
  unitsChanged: 0,
  removed: 0,
  removedDone: 0,
  renamed: 0,
  unitsCompleted: 0,
};

describe("chapter cleanup wording", () => {
  it("has nothing to do when the report is empty", () => {
    expect(hasCleanup(none)).toBe(false);
    expect(hasCleanup({ ...none, renamed: 1 })).toBe(true);
    expect(hasCleanup({ ...none, removed: 1 })).toBe(true);
  });

  it("asks with the counts and promises a backup", () => {
    const text = cleanupPrompt({ ...none, unitsChanged: 63, removed: 484, renamed: 12 });
    expect(text).toContain("484 leftover entries");
    expect(text).toContain("63 books");
    expect(text).toContain("12 damaged titles");
    expect(text).toContain("backup is taken first");
    expect(text).not.toContain("ticked");
    expect(text).not.toContain("finished");
  });

  it("warns about ticked entries and books that will finish", () => {
    const text = cleanupPrompt({
      ...none,
      unitsChanged: 1,
      removed: 1,
      removedDone: 1,
      unitsCompleted: 1,
    });
    expect(text).toContain("1 leftover entry");
    expect(text).toContain("1 book");
    expect(text).toContain("1 of the removed entries is ticked");
    expect(text).toContain("1 book will be marked finished");
  });

  it("puts the ticked warning straight after the removal, before repairs", () => {
    const text = cleanupPrompt({ ...none, unitsChanged: 2, removed: 3, removedDone: 2, renamed: 1 });
    expect(text.indexOf("removed entries are ticked")).toBeLessThan(text.indexOf("damaged title"));
  });

  it("still asks a question when only titles are repaired", () => {
    const text = cleanupPrompt({ ...none, unitsChanged: 1, renamed: 2 });
    expect(text).toContain("Repair 2 damaged titles in the chapter lists of 1 book?");
  });

  it("reports what was done", () => {
    expect(cleanupResult({ ...none, unitsChanged: 2, removed: 5, renamed: 1 })).toBe(
      "Removed 5 leftover entries and repaired 1 title across 2 books",
    );
    expect(cleanupResult({ ...none, unitsChanged: 1, renamed: 2 })).toBe(
      "Repaired 2 titles across 1 book",
    );
  });
});
