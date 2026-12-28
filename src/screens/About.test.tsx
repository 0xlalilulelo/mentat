import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { allAttributions } from "../lib/about";
import { About } from "./About";

// Server-rendered, so no Tauri runtime is needed: effects (the version lookup)
// do not run, and the panel must still render every credit.
describe("About panel", () => {
  const html = renderToStaticMarkup(<About onShowWelcome={() => {}} />);
  const text = html.replace(/<[^>]+>/g, " ").replace(/&amp;/g, "&").replace(/&#x27;/g, "'");

  it("shows a version line and a placeholder until the version loads", () => {
    expect(text).toContain("Version");
    expect(text).toContain("…");
  });

  it("shows every attribution with its licence and notice", () => {
    for (const a of allAttributions()) {
      expect(text, a.name).toContain(a.name);
      expect(text, `${a.name} licence`).toContain(a.licence);
      if (a.notice) expect(text, `${a.name} notice`).toContain(a.notice);
    }
  });

  it("explains the share-alike terms of the Greek packs", () => {
    expect(text).toContain("CC BY-SA 3.0");
    expect(text).toContain("same licence");
  });
});
