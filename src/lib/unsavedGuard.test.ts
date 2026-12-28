import { beforeEach, describe, expect, it, vi } from "vitest";

const confirmAction = vi.fn();
vi.mock("./confirm", () => ({
  confirmAction: (message: string) => confirmAction(message),
}));

import { confirmLeave, setUnsaved } from "./unsavedGuard";

describe("confirmLeave", () => {
  beforeEach(() => {
    confirmAction.mockReset();
    setUnsaved(null);
  });

  it("lets navigation through without asking when nothing is unsaved", async () => {
    expect(await confirmLeave()).toBe(true);
    expect(confirmAction).not.toHaveBeenCalled();
  });

  it("asks, and blocks navigation when the user declines", async () => {
    setUnsaved("this note");
    confirmAction.mockResolvedValueOnce(false);
    expect(await confirmLeave()).toBe(false);
    expect(confirmAction.mock.calls[0][0]).toContain("this note");
    // Still unsaved: the next attempt must ask again.
    confirmAction.mockResolvedValueOnce(false);
    expect(await confirmLeave()).toBe(false);
    expect(confirmAction).toHaveBeenCalledTimes(2);
  });

  it("allows navigation once the user agrees to discard, and stops asking", async () => {
    setUnsaved("this note");
    confirmAction.mockResolvedValueOnce(true);
    expect(await confirmLeave()).toBe(true);
    expect(await confirmLeave()).toBe(true);
    expect(confirmAction).toHaveBeenCalledTimes(1);
  });
});
