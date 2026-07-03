import { useEffect, useRef, useState } from "react";
import ePub, { type Book, type Rendition, type Location } from "epubjs";
import * as api from "../api";
import type { Resource } from "../api/types";
import { getErrorMessage } from "../lib/useAsync";
import { Btn, Spinner } from "./ui";
import { HighlightPane, type HighlightDraft } from "./HighlightPane";

// A full-screen embedded EPUB reader (epub.js). Bytes come from the Rust core as
// an ArrayBuffer (read_resource_file → tauri::ipc::Response); the last position is
// saved as a CFI + percentage per resource and restored on reopen. Strictly
// on-device: epub.js unzips in-memory and renders via blob: URLs (CSP allows
// blob: for frame/img/style/font).

export function EpubReader({ resource, onClose }: { resource: Resource; onClose: () => void }) {
  const viewerRef = useRef<HTMLDivElement>(null);
  const bookRef = useRef<Book | null>(null);
  const rendRef = useRef<Rendition | null>(null);
  const saveTimer = useRef<number | null>(null);
  const pending = useRef<{ cfi: string; pct: number } | null>(null);
  const [status, setStatus] = useState<"loading" | "ready" | "error">("loading");
  const [errMsg, setErrMsg] = useState("");
  const [percent, setPercent] = useState(resource.readPercent ?? 0);
  const [paneOpen, setPaneOpen] = useState(false);
  const [draft, setDraft] = useState<HighlightDraft | null>(null);
  const [currentCfi, setCurrentCfi] = useState(resource.readLocator ?? "");

  useEffect(() => {
    let cancelled = false;

    const open = async () => {
      try {
        const buf = await api.readResourceFile(resource.id);
        if (cancelled) return;
        const book = ePub(buf);
        bookRef.current = book;
        await book.ready;
        if (cancelled) return;

        // Percentage map: load the cached locations, else generate once and cache.
        const cached = await api.readingLocations(resource.id);
        if (cancelled) return;
        if (cached) {
          book.locations.load(cached);
        } else {
          await book.locations.generate(1000);
          if (cancelled) return;
          try {
            await api.setReadingLocations(resource.id, book.locations.save());
          } catch {
            /* caching is best-effort */
          }
        }
        if (cancelled || !viewerRef.current) return;

        const rendition = book.renderTo(viewerRef.current, {
          width: "100%",
          height: "100%",
          flow: "paginated",
          spread: "auto",
          allowScriptedContent: false, // EPUB scripts stay disabled (security)
        });
        rendRef.current = rendition;

        // Text selection → capture the quote + its exact CFI range and open the
        // highlight pane pre-filled (Impl. — in-reader highlighting).
        rendition.on("selected", (cfiRange: string) => {
          book
            .getRange(cfiRange)
            .then((range) => {
              const text = range?.toString?.().trim() ?? "";
              if (text) {
                setDraft({ quote: text, location: cfiRange });
                setPaneOpen(true);
              }
            })
            .catch(() => {
              /* selection resolved to no text */
            });
        });

        rendition.on("relocated", (loc: Location) => {
          const cfi = loc?.start?.cfi;
          if (!cfi) return;
          setCurrentCfi(cfi);
          let pct = (loc.start.percentage ?? 0) * 100;
          try {
            pct = book.locations.percentageFromCfi(cfi) * 100;
          } catch {
            /* fall back to the section percentage */
          }
          setPercent(pct);
          pending.current = { cfi, pct };
          if (saveTimer.current) window.clearTimeout(saveTimer.current);
          saveTimer.current = window.setTimeout(() => {
            void api.setReadingProgress(resource.id, cfi, pct).catch(() => {});
          }, 800);
        });

        await rendition.display(resource.readLocator ?? undefined);
        if (!cancelled) setStatus("ready");
      } catch (e) {
        if (!cancelled) {
          setErrMsg(getErrorMessage(e));
          setStatus("error");
        }
      }
    };
    void open();

    return () => {
      cancelled = true;
      if (saveTimer.current) window.clearTimeout(saveTimer.current);
      // Flush the last position so closing never loses a page.
      const p = pending.current;
      if (p) void api.setReadingProgress(resource.id, p.cfi, p.pct).catch(() => {});
      try {
        rendRef.current?.destroy();
      } catch {
        /* already torn down */
      }
      try {
        bookRef.current?.destroy();
      } catch {
        /* already torn down */
      }
    };
  }, [resource.id, resource.readLocator]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Don't page-flip / close while typing a highlight in the pane.
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA")) return;
      if (e.key === "ArrowLeft") void rendRef.current?.prev();
      else if (e.key === "ArrowRight") void rendRef.current?.next();
      else if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  return (
    <div className="reader-overlay">
      <header className="reader-head">
        <div className="reader-title truncate">{resource.title}</div>
        <div className="reader-pct">{Math.round(percent)}%</div>
        <Btn variant={paneOpen ? "subtle" : "ghost"} onClick={() => setPaneOpen((o) => !o)}>
          ✎ Highlight
        </Btn>
        <Btn variant="ghost" onClick={onClose}>
          Close
        </Btn>
      </header>
      <div className="reader-stage">
        {status !== "ready" && (
          <div className="reader-center">
            {status === "loading" ? <Spinner label="Opening book…" /> : <span className="reader-err">⚠ {errMsg}</span>}
          </div>
        )}
        <button className="reader-nav" aria-label="Previous page" onClick={() => void rendRef.current?.prev()}>
          ‹
        </button>
        <div ref={viewerRef} className="reader-viewer" />
        <button className="reader-nav" aria-label="Next page" onClick={() => void rendRef.current?.next()}>
          ›
        </button>
        {paneOpen && (
          <HighlightPane
            resourceId={resource.id}
            draft={draft}
            fallbackLocation={currentCfi}
            onClose={() => setPaneOpen(false)}
          />
        )}
      </div>
    </div>
  );
}
