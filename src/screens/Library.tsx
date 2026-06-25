import { useEffect, useState } from "react";
import * as api from "../api";
import type { Deck, Highlight, ModuleBrief, Note, NoteDetail, Resource, Track } from "../api/types";
import { useAsync, getErrorMessage } from "../lib/useAsync";
import { useToast } from "../components/toast";
import { Btn, Empty, ErrorBanner, Field, Panel, Pill, Spinner } from "../components/ui";

const ACQUIRE = ["to-acquire", "owned", "reading", "finished"];

export default function Library() {
  const [tab, setTab] = useState<"reading" | "notes">("reading");
  return (
    <>
      <div className="content-head">
        <div>
          <h1>Library</h1>
          <div className="subtitle">Reading, highlights, and the knowledge base.</div>
        </div>
        <div className="row">
          <Btn variant={tab === "reading" ? "primary" : "ghost"} onClick={() => setTab("reading")}>
            Reading
          </Btn>
          <Btn variant={tab === "notes" ? "primary" : "ghost"} onClick={() => setTab("notes")}>
            Notes
          </Btn>
        </div>
      </div>
      {tab === "reading" ? <Reading /> : <Notes />}
    </>
  );
}

// ---- Reading (resources + highlights) -------------------------------------

function Reading() {
  const toast = useToast();
  const tracks = useAsync(() => api.listTracks(), []);
  const [trackId, setTrackId] = useState<number | "all">("all");
  const resources = useAsync<Resource[]>(
    () => api.listResources(trackId === "all" ? undefined : trackId),
    [trackId],
  );
  const [selected, setSelected] = useState<number | null>(null);

  const setStatus = async (id: number, status: string) => {
    try {
      await api.setResourceStatus(id, status);
      void resources.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const current = resources.data?.find((r) => r.id === selected) ?? null;

  return (
    <div className="tracklist-cols">
      <Panel
        title="Resources"
        action={
          <select
            value={trackId}
            onChange={(e) => setTrackId(e.target.value === "all" ? "all" : Number(e.target.value))}
            style={{ width: 180 }}
          >
            <option value="all">All tracks</option>
            {(tracks.data ?? []).map((t: Track) => (
              <option key={t.id} value={t.id}>{t.name}</option>
            ))}
          </select>
        }
      >
        {resources.loading && <Spinner />}
        {resources.error && <ErrorBanner message={resources.error} onRetry={resources.reload} />}
        {resources.data && resources.data.length === 0 && <Empty>No resources.</Empty>}
        {resources.data && (
          <div className="list">
            {resources.data.map((r) => (
              <div
                key={r.id}
                className={`list-item ${selected === r.id ? "selected" : ""}`}
                onClick={() => setSelected(r.id)}
              >
                <div className="grow">
                  <div className="title truncate">
                    {r.title}
                    {r.publicDomain && <Pill tone="accent">public domain</Pill>}
                  </div>
                  <div className="sub truncate">
                    {[r.author, r.translator && `tr. ${r.translator}`, r.edition]
                      .filter(Boolean)
                      .join(" · ")}
                  </div>
                </div>
                <select
                  value={r.acquireStatus}
                  onClick={(e) => e.stopPropagation()}
                  onChange={(e) => void setStatus(r.id, e.target.value)}
                  style={{ width: 120 }}
                >
                  {ACQUIRE.map((s) => (
                    <option key={s} value={s}>{s}</option>
                  ))}
                </select>
              </div>
            ))}
          </div>
        )}
      </Panel>

      {current ? (
        <ResourceDetail resource={current} onChanged={() => void resources.reload()} />
      ) : (
        <Panel>
          <Empty>Select a resource to capture highlights.</Empty>
        </Panel>
      )}
    </div>
  );
}

function ResourceDetail({ resource, onChanged }: { resource: Resource; onChanged: () => void }) {
  const toast = useToast();
  const decks = useAsync<Deck[]>(() => api.listDecks(), []);
  const highlights = useAsync<Highlight[]>(() => api.listHighlights(resource.id), [resource.id]);
  const [quote, setQuote] = useState("");
  const [location, setLocation] = useState("");
  const [hlNote, setHlNote] = useState("");
  const [deckId, setDeckId] = useState<number | "">("");
  const [freq, setFreq] = useState(resource.resurfaceEveryDays?.toString() ?? "");

  useEffect(() => {
    setFreq(resource.resurfaceEveryDays?.toString() ?? "");
  }, [resource.id, resource.resurfaceEveryDays]);

  const add = async () => {
    if (!quote.trim()) return;
    try {
      await api.createHighlight({
        resourceId: resource.id,
        quote: quote.trim(),
        location: location.trim() || undefined,
        note: hlNote.trim() || undefined,
      });
      setQuote("");
      setLocation("");
      setHlNote("");
      void highlights.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const saveFreq = async () => {
    const n = freq.trim() === "" ? null : Number(freq);
    try {
      await api.setResourceResurface(resource.id, n);
      toast("Resurfacing frequency saved");
      onChanged();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const makeCard = async (id: number) => {
    if (deckId === "") {
      toast("Pick a deck first", true);
      return;
    }
    try {
      await api.highlightToCard(id, Number(deckId));
      toast("Card created from highlight");
      void highlights.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const toggleProcessed = async (h: Highlight) => {
    try {
      await api.setHighlightProcessed(h.id, !h.processed);
      void highlights.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const remove = async (id: number) => {
    try {
      await api.deleteHighlight(id);
      void highlights.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <Panel
      title={resource.title}
      action={
        <select
          value={deckId}
          onChange={(e) => setDeckId(e.target.value === "" ? "" : Number(e.target.value))}
          style={{ width: 200 }}
        >
          <option value="">Deck for → Card…</option>
          {(decks.data ?? []).map((d) => (
            <option key={d.id} value={d.id}>{d.name}</option>
          ))}
        </select>
      }
    >
      <div className="sub muted" style={{ marginBottom: 12 }}>
        {[resource.author, resource.translator && `tr. ${resource.translator}`, resource.isbn]
          .filter(Boolean)
          .join(" · ")}
      </div>

      <div className="row" style={{ marginBottom: 16 }}>
        <Field label="Resurface every (days)" hint="blank = daily default">
          <input
            type="number"
            min="1"
            value={freq}
            onChange={(e) => setFreq(e.target.value)}
            placeholder="daily"
            style={{ width: 140 }}
          />
        </Field>
        <Btn variant="subtle" onClick={() => void saveFreq()} style={{ alignSelf: "flex-end", marginBottom: 12 }}>
          Save frequency
        </Btn>
      </div>

      <div className="muted" style={{ fontSize: 12, marginBottom: 6 }}>CAPTURE HIGHLIGHT</div>
      <Field label="Quote">
        <textarea value={quote} onChange={(e) => setQuote(e.target.value)} rows={2} />
      </Field>
      <div className="row">
        <input
          type="text"
          placeholder="Location (e.g. p. 42)"
          value={location}
          onChange={(e) => setLocation(e.target.value)}
        />
        <input
          type="text"
          placeholder="Your note (optional)"
          value={hlNote}
          onChange={(e) => setHlNote(e.target.value)}
        />
        <Btn variant="primary" onClick={() => void add()}>Add</Btn>
      </div>

      <div className="muted" style={{ fontSize: 12, margin: "16px 0 6px" }}>
        HIGHLIGHTS · {highlights.data?.length ?? 0}
      </div>
      {highlights.loading && <Spinner />}
      {highlights.data && highlights.data.length === 0 && <Empty>No highlights yet.</Empty>}
      <div className="list">
        {(highlights.data ?? []).map((h) => (
          <div key={h.id} className="list-item" style={{ cursor: "default", alignItems: "flex-start" }}>
            <div className="grow">
              <div style={{ whiteSpace: "pre-wrap" }}>{h.quote}</div>
              {h.note && <div className="sub muted">{h.note}</div>}
              <div className="muted" style={{ fontSize: 11 }}>
                {[h.location, h.processed ? "processed" : "unprocessed", h.cardId ? "→ card" : null]
                  .filter(Boolean)
                  .join(" · ")}
              </div>
            </div>
            <div className="col" style={{ gap: 4 }}>
              <Btn variant="ghost" onClick={() => void makeCard(h.id)}>→ Card</Btn>
              <Btn variant="ghost" onClick={() => void toggleProcessed(h)}>
                {h.processed ? "Unprocess" : "Processed"}
              </Btn>
              <Btn variant="danger" onClick={() => void remove(h.id)}>✕</Btn>
            </div>
          </div>
        ))}
      </div>
    </Panel>
  );
}

// ---- Notes (knowledge base) -----------------------------------------------

function Notes() {
  const toast = useToast();
  const notes = useAsync<Note[]>(() => api.listNotes(), []);
  const decks = useAsync<Deck[]>(() => api.listDecks(), []);
  const modules = useAsync<ModuleBrief[]>(() => api.listModules(), []);
  const [selected, setSelected] = useState<number | null>(null);
  const [detail, setDetail] = useState<NoteDetail | null>(null);
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [deckId, setDeckId] = useState<number | "">("");
  const [moduleId, setModuleId] = useState<number | "">("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (selected === null) {
      setDetail(null);
      return;
    }
    api
      .getNote(selected)
      .then((d) => {
        setDetail(d);
        setTitle(d.note.title ?? "");
        setBody(d.body);
      })
      .catch((e) => toast(getErrorMessage(e), true));
  }, [selected, toast]);

  const create = async () => {
    try {
      const n = await api.createNote({ title: "Untitled" });
      await notes.reload();
      setSelected(n.id);
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const save = async () => {
    if (selected === null) return;
    setBusy(true);
    try {
      await api.saveNote({ id: selected, title, body });
      await notes.reload();
      toast("Note saved");
    } catch (e) {
      toast(getErrorMessage(e), true);
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (selected === null) return;
    try {
      await api.deleteNote(selected);
      setSelected(null);
      await notes.reload();
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const makeCard = async () => {
    if (selected === null || deckId === "") return;
    try {
      await api.noteToCard({ noteId: selected, deckId: Number(deckId) });
      toast("Card created from note");
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  const linkModule = async () => {
    if (selected === null || moduleId === "") return;
    try {
      await api.linkNoteEntity({
        noteId: selected,
        entityType: "module",
        entityId: Number(moduleId),
        linkType: "synthesis",
      });
      toast("Linked as the module's synthesis note");
    } catch (e) {
      toast(getErrorMessage(e), true);
    }
  };

  return (
    <div className="tracklist-cols">
      <Panel
        title="Notes"
        action={<Btn variant="primary" onClick={() => void create()}>+ New</Btn>}
      >
        {notes.loading && <Spinner />}
        {notes.data && notes.data.length === 0 && <Empty>No notes yet.</Empty>}
        <div className="list">
          {(notes.data ?? []).map((n) => (
            <div
              key={n.id}
              className={`list-item ${selected === n.id ? "selected" : ""}`}
              onClick={() => setSelected(n.id)}
            >
              <span className="dot" />
              <div className="grow">
                <div className="title truncate">{n.title ?? "Untitled"}</div>
                <div className="sub">{n.noteType}</div>
              </div>
            </div>
          ))}
        </div>
      </Panel>

      {selected === null ? (
        <Panel>
          <Empty>Select or create a note. Use [[Title]] to link notes.</Empty>
        </Panel>
      ) : (
        <Panel
          title="Edit note"
          action={
            <div className="row">
              <Btn variant="ghost" onClick={() => void remove()}>Delete</Btn>
              <Btn variant="primary" disabled={busy} onClick={() => void save()}>Save</Btn>
            </div>
          }
        >
          <Field label="Title">
            <input type="text" value={title} onChange={(e) => setTitle(e.target.value)} />
          </Field>
          <Field label="Body (Markdown · [[wikilinks]])">
            <textarea value={body} onChange={(e) => setBody(e.target.value)} rows={12} />
          </Field>

          <div className="row" style={{ marginTop: 6 }}>
            <select
              value={deckId}
              onChange={(e) => setDeckId(e.target.value === "" ? "" : Number(e.target.value))}
              style={{ width: 180 }}
            >
              <option value="">Deck for Note → Card…</option>
              {(decks.data ?? []).map((d) => (
                <option key={d.id} value={d.id}>{d.name}</option>
              ))}
            </select>
            <Btn variant="subtle" disabled={deckId === ""} onClick={() => void makeCard()}>
              Note → Card
            </Btn>
          </div>

          <div className="row" style={{ marginTop: 6 }}>
            <select
              value={moduleId}
              onChange={(e) => setModuleId(e.target.value === "" ? "" : Number(e.target.value))}
              style={{ width: 180 }}
            >
              <option value="">Link as synthesis for module…</option>
              {(modules.data ?? []).map((m) => (
                <option key={m.id} value={m.id}>
                  {m.trackName} · {m.name}
                </option>
              ))}
            </select>
            <Btn variant="subtle" disabled={moduleId === ""} onClick={() => void linkModule()}>
              Link to module
            </Btn>
          </div>

          {detail && detail.backlinks.length > 0 && (
            <div style={{ marginTop: 16 }}>
              <div className="muted" style={{ fontSize: 12, marginBottom: 6 }}>BACKLINKS</div>
              <div className="row row-wrap">
                {detail.backlinks.map((b) => (
                  <Pill key={b.noteId}>{b.title ?? "Untitled"}</Pill>
                ))}
              </div>
            </div>
          )}
        </Panel>
      )}
    </div>
  );
}
