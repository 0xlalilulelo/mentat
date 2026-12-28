import { describe, expect, it } from "vitest";
import { NAV } from "./nav";

describe("sidebar navigation", () => {
  it("lists the screens a learner uses, in order", () => {
    expect(NAV.map((n) => n.id)).toEqual([
      "today",
      "review",
      "curriculum",
      "library",
      "palaces",
      "progress",
      "settings",
    ]);
  });

  // The Train logger is unfinished and fitness-flavoured; it stays in the code
  // (Today can still open it for a vault with an old generated session) but is
  // not offered in the sidebar.
  it("does not offer Train", () => {
    expect(NAV.some((n) => n.id === "train")).toBe(false);
  });

  it("gives every entry a label and an icon", () => {
    for (const n of NAV) {
      expect(n.label.trim()).not.toBe("");
      expect(n.icon.trim()).not.toBe("");
    }
  });
});
