import { lazy, Suspense } from "react";
import type { Resource } from "../api/types";
import { Spinner } from "./ui";

// Picks the right in-app reader by file type and lazy-loads it, so epub.js and
// pdf.js land in separate on-demand chunks (only the one you open is fetched).
const EpubReader = lazy(() =>
  import("./EpubReader").then((m) => ({ default: m.EpubReader })),
);
const PdfReader = lazy(() =>
  import("./PdfReader").then((m) => ({ default: m.PdfReader })),
);

export function isReadable(filePath: string | null): boolean {
  const p = (filePath ?? "").toLowerCase();
  return p.endsWith(".epub") || p.endsWith(".pdf");
}

export function Reader({ resource, onClose }: { resource: Resource; onClose: () => void }) {
  const isPdf = (resource.filePath ?? "").toLowerCase().endsWith(".pdf");
  return (
    <Suspense
      fallback={
        <div className="reader-overlay">
          <div className="reader-center">
            <Spinner label="Loading reader…" />
          </div>
        </div>
      }
    >
      {isPdf ? (
        <PdfReader resource={resource} onClose={onClose} />
      ) : (
        <EpubReader resource={resource} onClose={onClose} />
      )}
    </Suspense>
  );
}
