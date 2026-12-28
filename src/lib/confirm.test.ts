import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { beforeEach, describe, expect, it, vi } from "vitest";

const pluginConfirm = vi.fn();
vi.mock("@tauri-apps/plugin-dialog", () => ({
  confirm: (...args: unknown[]) => pluginConfirm(...args),
}));

import { confirmAction } from "./confirm";

describe("confirmAction", () => {
  beforeEach(() => pluginConfirm.mockReset());

  it("resolves true only when the user accepts", async () => {
    pluginConfirm.mockResolvedValueOnce(true);
    expect(await confirmAction("Delete?")).toBe(true);
    pluginConfirm.mockResolvedValueOnce(false);
    expect(await confirmAction("Delete?")).toBe(false);
  });

  it("fails closed when the dialog cannot be shown", async () => {
    pluginConfirm.mockRejectedValueOnce(new Error("dialog unavailable"));
    expect(await confirmAction("Delete?")).toBe(false);
  });

  it("passes the message through", async () => {
    pluginConfirm.mockResolvedValueOnce(true);
    await confirmAction("Restore this snapshot?");
    expect(pluginConfirm.mock.calls[0][0]).toBe("Restore this snapshot?");
  });
});

// Tauri's dialog plugin replaces window.confirm with an async function, so
// `if (!window.confirm(...)) return;` never blocks: the promise is truthy and
// the destructive action runs unasked. Guard against that pattern returning.
describe("confirmation call sites", () => {
  const sources = (dir: string): string[] =>
    readdirSync(dir).flatMap((name) => {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) return sources(p);
      return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) ? [p] : [];
    });
  const files = sources(join(__dirname, ".."));

  it("never uses the synchronous-looking browser confirm", () => {
    const offenders = files.filter((f) =>
      /\b(window\.)?confirm\(/.test(
        readFileSync(f, "utf8").replace(/confirmAction\(/g, ""),
      ),
    );
    expect(offenders.filter((f) => !f.endsWith("confirm.ts"))).toEqual([]);
  });

  it("always awaits confirmAction", () => {
    const offenders = files.filter((f) => {
      if (f.endsWith("confirm.ts")) return false;
      const src = readFileSync(f, "utf8");
      const calls = src.match(/confirmAction\(/g)?.length ?? 0;
      const awaited = src.match(/await confirmAction\(/g)?.length ?? 0;
      return calls !== awaited;
    });
    expect(offenders).toEqual([]);
  });
});
