import { useEffect, useRef, useState } from "react";
import * as pdfjsLib from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import type { PDFDocumentProxy } from "pdfjs-dist";
import * as api from "../api";
import type { Resource } from "../api/types";
import { getErrorMessage } from "../lib/useAsync";
import { Btn, Spinner } from "./ui";
import { HighlightPane } from "./HighlightPane";

// pdf.js worker, bundled by Vite and served from the app origin (offline).
pdfjsLib.GlobalWorkerOptions.workerSrc = workerUrl;

type RenderHandle = { promise: Promise<void>; cancel: () => void };

// A render aborted by a rapid page flip throws RenderingCancelledException — not
// a real error, so it's swallowed.
function isCancelled(e: unknown): boolean {
  return (
    typeof e === "object" &&
    e !== null &&
    "name" in e &&
    (e as { name?: unknown }).name === "RenderingCancelledException"
  );
}

// In-app paginated PDF reader (pdf.js). Renders one page to a canvas; the current
// page + percentage are saved per resource so completion is tracked like EPUB.
// Bytes come from the Rust core (read_resource_file → ArrayBuffer); strictly
// on-device — no network, no external viewer.
export function PdfReader({ resource, onClose }: { resource: Resource; onClose: () => void }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const docRef = useRef<PDFDocumentProxy | null>(null);
  const loadingTaskRef = useRef<{
    promise: Promise<PDFDocumentProxy>;
    destroy: () => Promise<void>;
  } | null>(null);
  const taskRef = useRef<RenderHandle | null>(null);
  const saveTimer = useRef<number | null>(null);
  const [status, setStatus] = useState<"loading" | "ready" | "error">("loading");
  const [errMsg, setErrMsg] = useState("");
  const [total, setTotal] = useState(0);
  const [paneOpen, setPaneOpen] = useState(false);
  const [page, setPage] = useState(() => {
    const p = parseInt(resource.readLocator ?? "", 10);
    return Number.isFinite(p) && p > 0 ? p : 1;
  });

  // Load the document once.
  useEffect(() => {
    let cancelled = false;
    const open = async () => {
      try {
        const buf = await api.readResourceFile(resource.id);
        if (cancelled) return;
        // Point pdf.js at its bundled runtime assets (copied to public/pdfjs by
        // scripts/copy-pdfjs-assets.mjs). Without wasmUrl, scanned books —
        // glyphless OCR text over JPEG 2000 / JBIG2 page images — render blank,
        // because the OpenJPEG/JBIG2 WASM decoders can't be located. The font/cmap/
        // icc URLs cover non-embedded fonts, CJK, and colour profiles. WASM
        // instantiation needs 'wasm-unsafe-eval' in the CSP (tauri.conf.json).
        const task = pdfjsLib.getDocument({
          data: new Uint8Array(buf),
          wasmUrl: "/pdfjs/wasm/",
          standardFontDataUrl: "/pdfjs/standard_fonts/",
          cMapUrl: "/pdfjs/cmaps/",
          cMapPacked: true,
          iccUrl: "/pdfjs/iccs/",
        });
        loadingTaskRef.current = task;
        const doc = await task.promise;
        if (cancelled) return;
        docRef.current = doc;
        setTotal(doc.numPages);
        setStatus("ready");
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
      try {
        taskRef.current?.cancel();
      } catch {
        /* nothing rendering */
      }
      docRef.current = null;
      const lt = loadingTaskRef.current;
      loadingTaskRef.current = null;
      // Destroys the document and tears down the worker.
      if (lt) void lt.destroy().catch(() => {});
    };
  }, [resource.id]);

  // Render the current page (and save progress) whenever it changes.
  useEffect(() => {
    const doc = docRef.current;
    const canvas = canvasRef.current;
    if (status !== "ready" || !doc || !canvas) return;
    let cancelled = false;

    const renderPage = async () => {
      try {
        const n = Math.min(Math.max(1, page), doc.numPages);
        const pg = await doc.getPage(n);
        if (cancelled) return;

        const containerW = canvas.parentElement?.clientWidth ?? 800;
        const base = pg.getViewport({ scale: 1 });
        const fit = Math.min(2.5, Math.max(0.4, (containerW - 40) / base.width));
        const viewport = pg.getViewport({ scale: fit });
        const outputScale = window.devicePixelRatio || 1;

        canvas.width = Math.floor(viewport.width * outputScale);
        canvas.height = Math.floor(viewport.height * outputScale);
        canvas.style.width = `${Math.floor(viewport.width)}px`;
        canvas.style.height = `${Math.floor(viewport.height)}px`;

        taskRef.current?.cancel();
        const task = pg.render({
          canvas,
          viewport,
          transform: outputScale !== 1 ? [outputScale, 0, 0, outputScale, 0, 0] : undefined,
        });
        taskRef.current = task;
        await task.promise;
        if (cancelled) return;

        const pct = (n / doc.numPages) * 100;
        if (saveTimer.current) window.clearTimeout(saveTimer.current);
        saveTimer.current = window.setTimeout(() => {
          void api.setReadingProgress(resource.id, String(n), pct).catch(() => {});
        }, 600);
      } catch (e) {
        if (!cancelled && !isCancelled(e)) {
          setErrMsg(getErrorMessage(e));
          setStatus("error");
        }
      }
    };
    void renderPage();
    return () => {
      cancelled = true;
      // Stop an in-flight page paint immediately on flip/unmount (don't wait for
      // the next render to cancel it), and drop a pending progress save.
      try {
        taskRef.current?.cancel();
      } catch {
        /* nothing rendering */
      }
      if (saveTimer.current) {
        window.clearTimeout(saveTimer.current);
        saveTimer.current = null;
      }
    };
  }, [page, status, resource.id]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Don't page-flip / close while typing a highlight in the pane.
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA")) return;
      if (e.key === "ArrowLeft") setPage((p) => Math.max(1, p - 1));
      else if (e.key === "ArrowRight") setPage((p) => (total ? Math.min(total, p + 1) : p + 1));
      else if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [total, onClose]);

  const shown = total ? Math.min(page, total) : page;
  const pct = total ? Math.round((shown / total) * 100) : 0;

  return (
    <div className="reader-overlay">
      <header className="reader-head">
        <div className="reader-title truncate">{resource.title}</div>
        <div className="reader-pct">{total ? `p.${shown} / ${total} · ${pct}%` : ""}</div>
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
            {status === "loading" ? (
              <Spinner label="Opening PDF…" />
            ) : (
              <span className="reader-err">⚠ {errMsg}</span>
            )}
          </div>
        )}
        <button
          className="reader-nav"
          aria-label="Previous page"
          onClick={() => setPage((p) => Math.max(1, p - 1))}
        >
          ‹
        </button>
        <div className="reader-viewer reader-pdf">
          <canvas ref={canvasRef} />
        </div>
        <button
          className="reader-nav"
          aria-label="Next page"
          onClick={() => setPage((p) => (total ? Math.min(total, p + 1) : p + 1))}
        >
          ›
        </button>
        {paneOpen && (
          <HighlightPane
            resourceId={resource.id}
            draft={null}
            fallbackLocation={`p.${shown}`}
            onClose={() => setPaneOpen(false)}
          />
        )}
      </div>
    </div>
  );
}
