/**
 * A one-at-a-time gate for an async action. While one call is running, further
 * calls are dropped (not queued) — so a key-repeat or double click can't submit
 * the same action twice.
 */
export interface Gate {
  /** Run `task` unless one is already running. Resolves true if it ran. */
  run(task: () => Promise<void>): Promise<boolean>;
  busy(): boolean;
}

export function createGate(): Gate {
  let running = false;
  return {
    busy: () => running,
    async run(task) {
      if (running) return false;
      running = true;
      try {
        await task();
        return true;
      } finally {
        running = false;
      }
    },
  };
}
