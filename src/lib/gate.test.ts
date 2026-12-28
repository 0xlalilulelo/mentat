import { describe, expect, it } from "vitest";
import { createGate } from "./gate";

const deferred = () => {
  let resolve!: () => void;
  const promise = new Promise<void>((r) => (resolve = r));
  return { promise, resolve };
};

describe("createGate", () => {
  it("drops calls made while one is still running", async () => {
    const gate = createGate();
    const d = deferred();
    let runs = 0;
    const task = async () => {
      runs += 1;
      await d.promise;
    };
    const first = gate.run(task);
    const second = gate.run(task); // e.g. a key-repeat or double click
    expect(gate.busy()).toBe(true);
    d.resolve();
    expect(await first).toBe(true);
    expect(await second).toBe(false);
    expect(runs).toBe(1);
  });

  it("reopens after the task finishes", async () => {
    const gate = createGate();
    let runs = 0;
    await gate.run(async () => void (runs += 1));
    await gate.run(async () => void (runs += 1));
    expect(runs).toBe(2);
    expect(gate.busy()).toBe(false);
  });

  it("reopens even when the task throws", async () => {
    const gate = createGate();
    await expect(
      gate.run(async () => {
        throw new Error("boom");
      }),
    ).rejects.toThrow("boom");
    expect(gate.busy()).toBe(false);
    expect(await gate.run(async () => {})).toBe(true);
  });
});
