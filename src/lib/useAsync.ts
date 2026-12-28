import { useCallback, useEffect, useRef, useState } from "react";

/** Narrow an unknown thrown value (Tauri rejects with `{ kind, message }`). */
export function getErrorMessage(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  if (e && typeof e === "object" && "message" in e) {
    const m = (e as { message?: unknown }).message;
    return typeof m === "string" ? m : JSON.stringify(e);
  }
  return String(e);
}

export interface AsyncState<T> {
  data: T | null;
  error: string | null;
  loading: boolean;
  reload: () => Promise<void>;
  setData: (value: T | null) => void;
}

/** Run an async producer on mount and whenever `deps` change. */
export function useAsync<T>(fn: () => Promise<T>, deps: unknown[] = []): AsyncState<T> {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  // Only the most recent run may write state: a slow earlier response must not
  // overwrite a newer one (e.g. after the deps changed mid-flight).
  const latest = useRef(0);

  const run = useCallback(async () => {
    const mine = ++latest.current;
    setLoading(true);
    setError(null);
    try {
      const value = await fn();
      if (mine === latest.current) setData(value);
    } catch (e: unknown) {
      if (mine === latest.current) setError(getErrorMessage(e));
    } finally {
      if (mine === latest.current) setLoading(false);
    }
    // fn is intentionally re-created by the caller via deps
  }, deps); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    void run();
  }, [run]);

  return { data, error, loading, reload: run, setData };
}
