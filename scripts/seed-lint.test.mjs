import { describe, expect, it } from "vitest";
import { lintSeed, lintSubunit } from "./seed-lint.mjs";

describe("lintSubunit", () => {
  it.each([
    "The Presocratics and the Sophists",
    "6. Nominative and Accusative; Article",
    "Part I The Pre-Socratics",
    "Chapter 1",
    "Book III: Of the Consequences of Words",
    "Introduction",
    "Preface to the Second Edition",
    "Notes",
    "Bibliography",
    "Appendix A: Greek Alphabet",
    "ἐν ἀρχῇ ἦν ὁ λόγος",
    "Qu'est-ce que les Lumières?",
    "1984",
    "Covering Laws and Explanation",
    "The Index of Prohibited Books",
    "Contents of Consciousness",
    "§ 12. The Categorical Imperative",
    "Downloading the Future",
    "Image and Likeness",
    "XII",
    "7",
    "C++ and Systems Design",
    "Cost & Revenue (50% Margins)",
  ])("accepts a real chapter title: %s", (name) => {
    expect(lintSubunit(name)).toBeNull();
  });

  it.each([
    ["Back Cover", "front/back matter"],
    ["BACK COVER", "front/back matter"],
    ["Front cover", "front/back matter"],
    ["Cover", "front/back matter"],
    ["Title Page", "front/back matter"],
    ["Half Title", "front/back matter"],
    ["Copyright", "front/back matter"],
    ["Copyright Page", "front/back matter"],
    ["Contents", "front/back matter"],
    ["Table of Contents", "front/back matter"],
    ["Index", "front/back matter"],
    ["Dedication", "front/back matter"],
    ["About the Author", "front/back matter"],
    ["Also by Bertrand Russell", "front/back matter"],
    ["Titles of Related Interest Available from Hackett Publishing", "front/back matter"],
    ["Foucault front cover.pdf", "file name"],
    ["Foucault, pg 3.PDF", "file name"],
    ["9.pdf", "file name"],
    ["chapter01.xhtml", "file name"],
    ["Tittle Page", "front/back matter"],
    ["Brief Contents", "front/back matter"],
    ["Index of Proper Names", "front/back matter"],
    ["Photographic Credits", "front/back matter"],
    ["Newsletter Sign-up", "front/back matter"],
    ["End User License Agreement", "front/back matter"],
    ["download", "placeholder label"],
    ["download(12)", "placeholder label"],
    ["Binder1", "placeholder label"],
    ["IMG", "placeholder label"],
    ["FM2", "placeholder label"],
    ["Part II: How Markets Work\x00\x00\x00", "garbled text"],
    ["", "empty"],
    ["  ", "empty"],
    ["Foucaw謡뾣︊禬낎ʒÜࠢ挣퉸", "garbled text"],
    ["¡k\x13IBværô+-Û±cﬁ˘˝\x07ãžœús\"ØtÃ=´b\"ır\x13¶kº&", "garbled text"],
    ["‘?rÙ8(õˇ2ºü²•\x04åêù×hW*{–äIÝ$mÝ¹úł×¶ÿ˚5Á", "garbled text"],
    ["ÖOÝzøÌ8W` •-jëjìł7¬í•ñŸ˜{u±¶Xxþr˙ÏÔÖË−Bƒ€ÝTyè…Ã¹eÍ˜6S°ì6Bi»", "garbled text"],
  ])("rejects %j as %s", (name, reason) => {
    expect(lintSubunit(name)).toBe(reason);
  });

  it("rejects a non-string entry", () => {
    expect(lintSubunit(42)).toBe("not text");
    expect(lintSubunit({ a: 1 })).toBe("not text");
  });
});

describe("lintSeed", () => {
  const seed = {
    tracks: [
      {
        name: "Philosophy",
        modules: [
          {
            name: "Ancient",
            units: [
              { name: "Readings", subunits: ["Plato", "Back Cover"] },
              { name: "Republic" },
            ],
          },
        ],
      },
    ],
  };

  it("reports each bad entry with where it is", () => {
    expect(lintSeed(seed)).toEqual([
      {
        track: "Philosophy",
        module: "Ancient",
        unit: "Readings",
        index: 1,
        name: "Back Cover",
        reason: "front/back matter",
      },
    ]);
  });

  it("is clean for units without sub-units and for an empty seed", () => {
    expect(lintSeed({ tracks: [{ name: "T", modules: [{ name: "M", units: [{ name: "U" }] }] }] })).toEqual([]);
    expect(lintSeed({})).toEqual([]);
  });

  const withList = (subunits) => ({
    tracks: [{ name: "T", modules: [{ name: "M", units: [{ name: "U", subunits }] }] }],
  });

  it("accepts a numbered run of chapters", () => {
    expect(lintSeed(withList(["I", "II", "III"]))).toEqual([]);
    expect(lintSeed(withList(["Preface", "1", "2", "3", "Notes"]))).toEqual([]);
  });

  it("flags a lone number among titled chapters as a stray page label", () => {
    const found = lintSeed(withList(["Preface", "12", "The Argument"]));
    expect(found.map((f) => [f.name, f.reason])).toEqual([["12", "bare number"]]);
  });

  it("flags an empty sub-unit list, which should be omitted instead", () => {
    const s = { tracks: [{ name: "T", modules: [{ name: "M", units: [{ name: "U", subunits: [] }] }] }] };
    expect(lintSeed(s)).toEqual([
      { track: "T", module: "M", unit: "U", index: -1, name: "", reason: "empty sub-unit list" },
    ]);
  });
});
