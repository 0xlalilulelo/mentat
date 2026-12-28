import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { ATTRIBUTION_GROUPS, allAttributions, type Attribution } from "./about";

const root = resolve(__dirname, "../..");
const read = (path: string): string => readFileSync(resolve(root, path), "utf8");

const all = allAttributions();
const covers = (pkg: string): boolean => all.some((a) => a.packages?.includes(pkg));
const byName = (name: string): Attribution => {
  const found = all.find((a) => a.name === name);
  if (!found) throw new Error(`no attribution named ${name}`);
  return found;
};

describe("About attributions", () => {
  it("gives every entry a name, a licence and an https link", () => {
    expect(all.length).toBeGreaterThan(0);
    for (const a of all) {
      expect(a.name.trim(), "name").not.toBe("");
      expect(a.licence.trim(), `${a.name} licence`).not.toBe("");
      expect(a.url, `${a.name} url`).toMatch(/^https:\/\//);
    }
  });

  it("has no duplicate entries and no empty groups", () => {
    const names = all.map((a) => a.name);
    expect(new Set(names).size).toBe(names.length);
    for (const group of ATTRIBUTION_GROUPS) {
      expect(group.items.length, group.title).toBeGreaterThan(0);
    }
  });

  it("credits the Greek data under its share-alike licence", () => {
    const morph = byName("MorphGNT: SBLGNT Edition");
    expect(morph.licence).toBe("CC BY-SA 3.0");
    expect(morph.notice).toContain("Tauber");
    const lexicon = byName("MorphGNT morphological-lexicon");
    expect(lexicon.licence).toBe("CC BY-SA 3.0");
  });

  it("carries the SBL Greek New Testament copyright line", () => {
    const sbl = byName("SBL Greek New Testament");
    expect(sbl.notice).toContain("Society of Biblical Literature");
    expect(sbl.notice).toContain("Logos Bible Software");
    expect(sbl.notice).toContain("2010");
  });

  it("lists every runtime JavaScript package the app ships", () => {
    const pkg = JSON.parse(read("package.json")) as { dependencies: Record<string, string> };
    const missing = Object.keys(pkg.dependencies).filter((name) => !covers(name));
    expect(missing).toEqual([]);
  });

  it("lists every Rust library the app is built from", () => {
    const cargo = read("src-tauri/Cargo.toml");
    const section = cargo.split(/^\[dependencies\]$/m)[1]?.split(/^\[/m)[0] ?? "";
    const crates = [...section.matchAll(/^([a-z0-9_-]+)\s*=/gm)].map((m) => m[1]);
    expect(crates.length).toBeGreaterThan(5);
    expect(crates.filter((name) => !covers(name))).toEqual([]);
  });

  it("lists every font the app loads, under the Open Font License", () => {
    const fonts = [...read("src/main.tsx").matchAll(/import "(@fontsource[^/]*\/[^/"]+)/g)].map(
      (m) => m[1],
    );
    expect(new Set(fonts).size).toBeGreaterThanOrEqual(4);
    for (const font of new Set(fonts)) {
      const entry = all.find((a) => a.packages?.includes(font));
      expect(entry, font).toBeDefined();
      expect(entry?.licence).toBe("SIL Open Font License 1.1");
    }
  });
});
