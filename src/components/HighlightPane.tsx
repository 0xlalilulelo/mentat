import { useEffect, useState } from "react";
import * as api from "../api";
import type { Highlight } from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "./toast";
import { Btn } from "./ui";

// A captured selection handed from a reader: the quote plus its precise location
// (an EPUB CFI range). PDFs pass none — their quote is typed and the location is
// the current page (see `fallbackLocation`).
export interface HighlightDraft {
  quote: string;
  location: string;
}

// CFIs are precise but unreadable; show a friendly label in the UI while storing
// the real locator.
function locationLabel(loc: string): string {
  if (!loc) return "";
  return loc.startsWith("epubcfi(") ? "selected passage" : loc;
}

// The in-reader highlight side pane (both readers). Capture a highlight without
// leaving the book — the reading area stays visible to the left. Shows this
// book's existing highlights so they can be reviewed and deleted in place.
export function HighlightPane({
  resourceId,
  draft,
  fallbackLocation,
  onClose,
}: {
  resourceId: number;
  draft: HighlightDraft | null; // a fresh EPUB selection (quote + CFI)
  fallbackLocation: string; // live current location for typed/manual saves
  onClose: () => void;
}) {
  const toast = useToast();
  const list = useAsync<Highlight[]>(() => api.listHighlights(resourceId), [resourceId]);
  const [quote, setQuote] = useState("");
  const [note, setNote] = useState("");
  const [location, setLocation] = useState(fallbackLocation);

  // A new selection seeds the form (quote + its exact location).
  useEffect(() => {
    if (draft) {
      setQuote(draft.quote);
      setLocation(draft.location);
    }
  }, [draft]);

  // While idle (no quote in progress), keep the location tracking the reader —
  // so a typed PDF highlight lands on whatever page is currently shown.
  useEffect(() => {
    if (!quote.trim()) setLocation(fallbackLocation);
  }, [fallbackLocation, quote]);

  const save = async () => {
    const q = quote.trim();
    if (!q) return;
    try {
      await api.createHighlight({
        resourceId,
        quote: q,
        location: location.trim() || undefined,
        note: note.trim() || undefined,
      });
      setQuote("");
      setNote("");
      void list.reload();
      toast("Highlight saved");
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const remove = async (id: number) => {
    try {
      await api.deleteHighlight(id);
      void list.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const items = list.data ?? [];

  return (
    <aside className="reader-hl-pane">
      <div className="reader-hl-head">
        <span>Highlights · {items.length}</span>
        <Btn variant="ghost" onClick={onClose} aria-label="Close highlights">
          ✕
        </Btn>
      </div>

      <div className="reader-hl-form">
        <textarea
          value={quote}
          onChange={(e) => setQuote(e.target.value)}
          rows={4}
          placeholder="Select text in the book, or type/paste the quote here"
        />
        <textarea
          value={note}
          onChange={(e) => setNote(e.target.value)}
          rows={2}
          placeholder="Your note (optional)"
        />
        <div className="row spread">
          <span className="muted" style={{ fontSize: 11 }}>
            {locationLabel(location) || "no location"}
          </span>
          <Btn variant="primary" onClick={() => void save()} disabled={!quote.trim()}>
            Save highlight
          </Btn>
        </div>
      </div>

      <div className="reader-hl-list">
        {items.length === 0 && <div className="muted" style={{ fontSize: 12 }}>No highlights yet.</div>}
        {items.map((h) => (
          <div key={h.id} className="reader-hl-item">
            <div className="grow">
              <div style={{ whiteSpace: "pre-wrap" }}>{h.quote}</div>
              {h.note && <div className="sub muted">{h.note}</div>}
              {h.location && (
                <div className="muted" style={{ fontSize: 11 }}>{locationLabel(h.location)}</div>
              )}
            </div>
            <Btn variant="ghost" onClick={() => void remove(h.id)} aria-label="Delete highlight">
              ✕
            </Btn>
          </div>
        ))}
      </div>
    </aside>
  );
}
