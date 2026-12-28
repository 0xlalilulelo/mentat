import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { DOCUMENT_EXTENSIONS, openPathPatterns } from "./documents";

const root = resolve(__dirname, "../..");
const read = (path: string): string => readFileSync(resolve(root, path), "utf8");

interface Capability {
  permissions: (string | { identifier: string; allow?: { path: string }[] })[];
}

const capability = JSON.parse(read("src-tauri/capabilities/default.json")) as Capability;
const allowed = capability.permissions
  .flatMap((p) => (typeof p === "object" && p.identifier === "opener:allow-open-path" ? p.allow ?? [] : []))
  .map((entry) => entry.path);

/** The capability's glob dialect, as far as these patterns use it. */
const matches = (pattern: string, path: string): boolean => {
  const source = pattern
    .replace(/[.+^${}()|\\]/g, "\\$&")
    .replace(/\*\*\//g, "\u0000")
    .replace(/\*/g, "[^/]*")
    .replace(/\u0000/g, "(?:.*/)?");
  return new RegExp(`^${source}$`).test(path);
};
const canOpen = (path: string): boolean => allowed.some((p) => matches(p, path));

describe("which files the app may hand to the operating system", () => {
  it("never allows every path", () => {
    expect(allowed.length).toBeGreaterThan(0);
    for (const pattern of allowed) {
      expect(pattern).not.toBe("**");
      expect(pattern).not.toMatch(/\*$/);
    }
  });

  it("is exactly the document list, in any letter case", () => {
    expect(allowed).toEqual(openPathPatterns());
    for (const ext of DOCUMENT_EXTENSIONS) {
      expect(canOpen(`C:/Books/Plato/Republic.${ext}`), ext).toBe(true);
      expect(canOpen(`C:/Books/Plato/Republic.${ext.toUpperCase()}`), ext).toBe(true);
    }
  });

  it("refuses programs, scripts and shortcuts", () => {
    for (const bad of ["setup.exe", "run.bat", "run.cmd", "x.ps1", "x.vbs", "x.lnk", "x.msi", "book.pdf.exe", "noextension"]) {
      expect(canOpen(`C:/Books/${bad}`), bad).toBe(false);
    }
  });

  it("matches the list the Rust side enforces when a file is attached", () => {
    const rust = read("src-tauri/src/util.rs").match(/DOCUMENT_EXTS: &\[&str\] = &\[([^\]]+)\]/);
    const exts = [...(rust?.[1] ?? "").matchAll(/"([a-z0-9]+)"/g)].map((m) => m[1]);
    expect(exts.sort()).toEqual([...DOCUMENT_EXTENSIONS].sort());
  });

  it("offers no all-files option when attaching a book", () => {
    const library = read("src/screens/Library.tsx");
    expect(library).not.toContain('extensions: ["*"]');
    expect(library).toContain("DOCUMENT_EXTENSIONS");
  });
});
