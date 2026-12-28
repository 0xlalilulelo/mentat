import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { showCyclePanel } from "./retiredCycles";

const screens = resolve(__dirname, "../screens");
const sources = readdirSync(screens)
  .filter((f) => f.endsWith(".tsx") && !f.includes(".test."))
  .map((f) => ({ file: f, text: readFileSync(resolve(screens, f), "utf8") }));

// Training cycles were retired (the app is learning-only). The feature stays
// reachable only for a vault that already holds a cycle, so its owner can
// export or delete it; nobody can start a new one.
describe("retired training cycles", () => {
  it("hides the cycles panel unless the vault already has a cycle", () => {
    expect(showCyclePanel(null)).toBe(false);
    expect(showCyclePanel([])).toBe(false);
    expect(showCyclePanel([{ id: 1 }])).toBe(true);
  });

  it("offers no way to import a cycle from any screen", () => {
    for (const { file, text } of sources) {
      expect(text, file).not.toContain("importCycleXlsx");
      expect(text, file).not.toMatch(/Import (next )?cycle/i);
      expect(text, file).not.toContain("cycleTargetTracks");
    }
  });
});
