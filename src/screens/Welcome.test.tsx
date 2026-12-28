import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { WELCOME_STEPS } from "../lib/onboarding";
import Welcome from "./Welcome";

describe("Welcome page", () => {
  const html = renderToStaticMarkup(<Welcome vaultPath={"C:\\Vault"} onDone={() => {}} />);
  const text = html.replace(/<[^>]+>/g, " ");

  it("shows every step with its button", () => {
    for (const step of WELCOME_STEPS) {
      expect(text).toContain(step.title);
      if (step.action) expect(text).toContain(step.action);
    }
  });

  it("tells the user where their data is and how to skip", () => {
    expect(text).toContain("C:\\Vault");
    expect(text).toContain("Skip for now");
    expect(text).toContain("Nothing is sent");
  });
});
